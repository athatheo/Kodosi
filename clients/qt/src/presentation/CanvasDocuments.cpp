#include "presentation/CanvasDocuments.hpp"
#include "presentation/SessionCatalogModel.hpp"

#include <kodosi_runtime.h>

#include <QJsonDocument>
#include <QSet>
#include <QUuid>

#include <algorithm>
#include <utility>

namespace kodosi {
namespace {
constexpr qsizetype partLetters = 256 * 1024 / 3 * 4;

QString newId()
{
    return QUuid::createUuidV7().toString(QUuid::WithoutBraces);
}
}

void PipeParts::open()
{
    m_filling.clear();
    m_next = 0;
}

void PipeParts::close()
{
    m_filling.clear();
    m_next = -1;
}

void PipeParts::lose()
{
    m_filling.clear();
}

PipeParts::Taken PipeParts::take(const QJsonObject& part)
{
    if (m_next < 0)
        return {};
    const auto data = QByteArray::fromBase64Encoding(part.value(QStringLiteral("data")).toString().toLatin1(),
        QByteArray::AbortOnBase64DecodingErrors);
    if (!data || part.value(QStringLiteral("sequence")).toInteger() != m_next) {
        close();
        return { .broken = true, .frame = std::nullopt };
    }
    ++m_next;
    m_filling += *data;
    if (part.value(QStringLiteral("more")).toBool())
        return {};
    return { .broken = false, .frame = std::exchange(m_filling, {}) };
}

bool CanvasDocuments::transmit(const QString& pipe, const QString& frame, bool motion)
{
    const auto id = connection(pipe);
    if (id.isEmpty())
        return false;
    for (qsizetype at = 0; at < frame.size(); at += partLetters) {
        const QJsonObject fields { { QStringLiteral("type"), QStringLiteral("document.send") },
            { QStringLiteral("requestId"), newId() }, { QStringLiteral("pipe"), id },
            { QStringLiteral("more"), at + partLetters < frame.size() },
            { QStringLiteral("data"), frame.mid(at, partLetters) } };
        if (const auto sent = m_commands.send(QJsonDocument(fields).toJson(QJsonDocument::Compact)); !sent) {
            if (motion && at == 0 && frame.size() <= partLetters && sent.error().ffiResult == KODOSI_FFI_BUSY)
                return false;
            renew(pipe);
            return false;
        }
    }
    return true;
}

CanvasDocuments::CanvasDocuments(
    CommandDispatcher& commands, VideoWatcher& videos, SessionCatalogModel& sessions, QObject* parent)
    : QObject(parent)
    , m_commands(commands)
    , m_videos(videos)
    , m_sessions(sessions)
{
    connect(&sessions, &SessionCatalogModel::authoritativeSnapshotApplied, this, &CanvasDocuments::observe);
    connect(&sessions, &SessionCatalogModel::dosiCanvasesChanged, this, &CanvasDocuments::observe);
}

CanvasDocuments::~CanvasDocuments()
{
    for (auto open = m_pipes.begin(); open != m_pipes.end(); ++open)
        unwatch(*open);
}

bool CanvasDocuments::command(const QString& type, QJsonObject fields, const QString& requestId)
{
    fields.insert(QStringLiteral("type"), type);
    fields.insert(QStringLiteral("requestId"), requestId.isEmpty() ? newId() : requestId);
    return m_commands.send(QJsonDocument(fields).toJson(QJsonDocument::Compact)).has_value();
}

QString CanvasDocuments::open(const QString& sessionId, const QString& key)
{
    return openPipe(sessionId, key, {});
}

QString CanvasDocuments::openVideo(const QString& sessionId, const QString& key, std::shared_ptr<VideoSink> sink)
{
    const auto held = std::find_if(m_pipes.cbegin(), m_pipes.cend(),
        [&](const Pipe& open) { return open.video && open.sessionId == sessionId && open.key == key; });
    if (held != m_pipes.cend()) {
        const auto taken = held.key();
        close(taken);
        emit closed(taken, {});
    }
    return openPipe(sessionId, key, std::move(sink));
}

QString CanvasDocuments::openPipe(const QString& sessionId, const QString& key, std::shared_ptr<VideoSink> video)
{
    const auto pipe = newId();
    auto& open = *m_pipes.insert(pipe,
        { .sessionId = sessionId, .key = key, .parts = {}, .video = std::move(video), .watched = false, .connection = {} });
    registerPipe(pipe, open, pipe);
    if (!open.connection.isEmpty())
        return pipe;
    remove(pipe);
    return {};
}

void CanvasDocuments::registerPipe(const QString& pipe, Pipe& open, const QString& id)
{
    m_opening.removeIf([&pipe](QHash<QString, QString>::iterator asked) { return asked.value() == pipe; });
    const auto request = newId();
    const QJsonObject fields { { QStringLiteral("sessionId"), open.sessionId }, { QStringLiteral("pipe"), id },
        { QStringLiteral("key"), open.key } };
    open.parts.close();
    m_handles.remove(open.connection);
    open.connection.clear();
    if (command(QStringLiteral("document.open"), fields, request)) {
        open.connection = id;
        m_handles.insert(id, pipe);
        m_opening.insert(request, pipe);
    }
}

QString CanvasDocuments::connection(const QString& pipe) const
{
    const auto found = m_pipes.constFind(pipe);
    return found == m_pipes.cend() ? QString {} : found->connection;
}

bool CanvasDocuments::send(const QString& pipe, const QString& frame)
{
    return transmit(pipe, frame, false);
}

void CanvasDocuments::sendVideo(const QString& pipe, const QByteArray& bytes, bool motion)
{
    transmit(pipe, QString::fromLatin1(bytes.toBase64()), motion);
}

void CanvasDocuments::close(const QString& pipe)
{
    const auto id = connection(pipe);
    remove(pipe);
    if (!id.isEmpty())
        command(QStringLiteral("document.close"), { { QStringLiteral("pipe"), id } });
}

void CanvasDocuments::unwatch(Pipe& open)
{
    if (std::exchange(open.watched, false))
        m_videos.unwatch(open.connection);
}

void CanvasDocuments::remove(const QString& pipe)
{
    const auto found = m_pipes.find(pipe);
    if (found == m_pipes.end())
        return;
    unwatch(*found);
    m_handles.remove(found->connection);
    m_opening.removeIf([&pipe](QHash<QString, QString>::iterator asked) { return asked.value() == pipe; });
    m_pipes.erase(found);
}

void CanvasDocuments::apply(const QJsonObject& event)
{
    const auto type = event.value(QStringLiteral("type")).toString();
    if (type == QStringLiteral("document.result") || type == QStringLiteral("document.error")) {
        const auto pipe = m_opening.take(event.value(QStringLiteral("requestId")).toString());
        const auto found = m_pipes.find(pipe);
        if (found == m_pipes.end())
            return;
        if (type == QStringLiteral("document.error")) {
            remove(pipe);
            emit closed(pipe, event.value(QStringLiteral("message")).toString());
        } else if (found->video && !std::exchange(found->watched, true)) {
            m_videos.watch(found->connection, found->video);
        }
        return;
    }
    const auto pipe = m_handles.value(event.value(QStringLiteral("pipe")).toString());
    const auto found = m_pipes.find(pipe);
    if (found == m_pipes.end())
        return;
    if (type == QStringLiteral("document.opened")) {
        found->parts.open();
        emit opened(pipe);
        return;
    }
    if (type == QStringLiteral("document.lost")) {
        found->parts.lose();
        emit lost(pipe, event.value(QStringLiteral("message")).toString());
        return;
    }
    if (type == QStringLiteral("document.closed")) {
        remove(pipe);
        emit closed(pipe, {});
        return;
    }
    if (type != QStringLiteral("document.frame"))
        return;
    const auto taken = found->parts.take(event);
    if (taken.broken)
        renew(pipe);
    else if (taken.frame)
        emit received(pipe, QString::fromLatin1(taken.frame->toBase64()));
}

void CanvasDocuments::closeAll()
{
    m_opening.clear();
    m_handles.clear();
    const auto pipes = m_pipes.keys();
    for (auto open = m_pipes.begin(); open != m_pipes.end(); ++open) {
        unwatch(*open);
        open->parts.close();
        if (!open->connection.isEmpty())
            command(QStringLiteral("document.close"), { { QStringLiteral("pipe"), open->connection } });
    }
    m_pipes.clear();
    for (const auto& pipe : pipes)
        emit closed(pipe, {});
    emit resetAll();
}

void CanvasDocuments::renewPipes()
{
    const auto pipes = m_pipes.keys();
    for (const auto& pipe : pipes)
        renew(pipe);
}

void CanvasDocuments::renew(const QString& pipe)
{
    const auto found = m_pipes.find(pipe);
    if (found == m_pipes.end() || found->connection.isEmpty())
        return;
    unwatch(*found);
    command(QStringLiteral("document.close"), { { QStringLiteral("pipe"), found->connection } });
    registerPipe(pipe, *found, newId());
    emit lost(pipe, {});
}

void CanvasDocuments::observe()
{
    const bool waiting = std::ranges::any_of(m_pipes, [](const Pipe& open) { return open.connection.isEmpty(); });
    if (!waiting)
        return;
    const auto owners = m_sessions.canvasOwners();
    const QSet<QString> listed(owners.cbegin(), owners.cend());
    for (auto open = m_pipes.begin(); open != m_pipes.end(); ++open) {
        if (open->connection.isEmpty() && listed.contains(open->sessionId))
            registerPipe(open.key(), *open, newId());
    }
}
}
