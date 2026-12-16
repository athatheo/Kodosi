#include "presentation/CanvasModel.hpp"
#include "presentation/AgentPictures.hpp"
#include "presentation/Link.hpp"
#include "presentation/SessionCatalogModel.hpp"
#include "runtime/RuntimeBridge.hpp"

#include <kodosi_runtime.h>

#include <QDateTime>
#include <QDesktopServices>
#include <QDir>
#include <QJsonArray>
#include <QJsonDocument>
#include <QSet>
#include <QTimer>
#include <QUuid>

#include <algorithm>
#include <array>
#include <cmath>
#include <utility>

namespace kodosi {
namespace {
constexpr qsizetype mostStoredBytes = 64 * 1024 * 1024;
constexpr qint64 mostItemBytes = 32 * 1024 * 1024;
constexpr qsizetype mostWords = 600;
constexpr int mostPublished = 16;
constexpr int mostRounds = 4;
const auto browserItem = QStringLiteral("browser");
const auto screenItem = QStringLiteral("screen");
const auto pageScheme = QStringLiteral("kodosi-canvas");

quint64 number(const QVariant& value)
{
    return value.toULongLong();
}

quint64 windowRevision(const SessionCatalogModel::Session& session)
{
    if (!session.isOwner || !session.projectId.isEmpty() || !session.sharedWith.isEmpty()
        || session.status != QStringLiteral("running") || session.stalled
        || (session.kind != QStringLiteral("local") && session.connectionState != QStringLiteral("connected")))
        return 0;
    return number(session.canvas.value(QStringLiteral("desktopRevision")));
}

qint64 now()
{
    return QDateTime::currentMSecsSinceEpoch();
}

std::optional<QByteArray> decoded(const QJsonValue& value)
{
    auto result = QByteArray::fromBase64Encoding(
        value.toString().toLatin1(), QByteArray::AbortOnBase64DecodingErrors);
    if (!value.isString() || !result)
        return std::nullopt;
    return std::move(*result);
}

QString writtenOut(const QString& text)
{
    QString shown;
    for (const char32_t codepoint : text.toUcs4()) {
        const auto category = QChar::category(codepoint);
        const bool breaks = category == QChar::Other_Control || category == QChar::Other_Format || codepoint == 0x85
            || codepoint == 0x2028 || codepoint == 0x2029;
        shown += breaks ? QStringLiteral("\\u{%1}").arg(QString::number(static_cast<uint>(codepoint), 16).toUpper())
                        : QString::fromUcs4(&codepoint, 1);
    }
    return shown;
}

QString oneLine(const QString& text)
{
    QString line;
    line.reserve(text.size());
    for (const auto character : text) {
        const auto category = character.category();
        const bool breaks = category == QChar::Other_Control || category == QChar::Other_Format
            || character == QChar(0x85) || character == QChar::LineSeparator || character == QChar::ParagraphSeparator;
        line.append(breaks ? QChar(u' ') : character);
    }
    return line.split(u' ', Qt::SkipEmptyParts).join(u' ');
}
}

CanvasModel::CanvasModel(CommandDispatcher& commands, SessionCatalogModel& sessions, quint64 started, QObject* parent)
    : QObject(parent)
    , m_commands(commands)
    , m_sessions(sessions)
    , m_started(started)
{
    connect(&sessions, &SessionCatalogModel::authoritativeSnapshotApplied, this, &CanvasModel::observe);
    connect(&sessions, &SessionCatalogModel::dosiCanvasesChanged, this, &CanvasModel::observe);
}

QString CanvasModel::storedId(const QString& sessionId, const QString& key)
{
    return sessionId + QLatin1Char('\n') + key;
}

QList<CanvasModel::Shown> CanvasModel::shown(const QString& sessionId) const
{
    const auto session = m_sessions.session(sessionId);
    if (!session || session->canvas.isEmpty())
        return {};
    QList<Shown> result;
    for (const auto& value : session->canvas.value(QStringLiteral("items")).toList()) {
        const auto item = value.toMap();
        result.append({ item.value(QStringLiteral("key")).toString(), number(item.value(QStringLiteral("changed"))) });
    }
    const auto browser = session->canvas.value(QStringLiteral("browser")).toMap();
    if (!browser.isEmpty())
        result.append({ browserItem, number(browser.value(QStringLiteral("changed"))) });
    if (session->canvas.value(screenItem).typeId() == QMetaType::QVariantMap)
        result.append({ screenItem, 0 });
    return result;
}

std::optional<CanvasModel::Mark> CanvasModel::mark(const QString& sessionId, const QString& name) const
{
    const auto session = m_sessions.session(sessionId);
    const auto mark = session ? session->canvas.value(name).toMap() : QVariantMap {};
    if (mark.isEmpty())
        return std::nullopt;
    return Mark { mark.value(QStringLiteral("key")).toString(), number(mark.value(QStringLiteral("at"))) };
}

QVariantMap CanvasModel::item(const QString& sessionId, const QString& key) const
{
    const auto session = m_sessions.session(sessionId);
    if (!session)
        return {};
    for (const auto& value : session->canvas.value(QStringLiteral("items")).toList()) {
        if (const auto item = value.toMap(); item.value(QStringLiteral("key")).toString() == key)
            return item;
    }
    return {};
}

void CanvasModel::touch()
{
    ++m_revision;
    emit changed();
}

void CanvasModel::observe()
{
    QSet<QString> ids;
    bool moved = false;
    bool retired = false;
    for (const auto& id : m_sessions.canvasOwners()) {
        ids.insert(id);
        const auto entries = shown(id);
        if (!m_firstSeen.contains(id)) {
            quint64 newest = 0;
            for (const auto& entry : entries)
                newest = std::max(newest, entry.changed);
            m_firstSeen.insert(id, newest);
        }
        if (!m_opened.contains(id)) {
            m_opened.insert(id, m_started);
            m_noticed.insert(id, m_started);
        }
        const auto session = m_sessions.session(id).value_or(SessionCatalogModel::Session {});
        const auto& canvas = session.canvas;
        const auto revision = windowRevision(session);
        if (const auto old = m_desktops.constFind(id);
            old != m_desktops.cend() && (!revision || old->incarnation != session.incarnationId)) {
            m_desktops.erase(old);
            retired = true;
        }
        if (revision) {
            auto& desktop = m_desktops[id];
            if (revision != desktop.revision) {
                desktop.incarnation = session.incarnationId;
                desktop.revision = revision;
                readDesktop(id, desktop);
            }
        }
        if (canvas.value(browserItem).toMap().value(QStringLiteral("state")).toString() != QStringLiteral("asleep"))
            m_woken.remove(id);
        const auto sequence = number(canvas.value(QStringLiteral("sequence")));
        if (!m_sequences.contains(id) || m_sequences.value(id) != sequence) {
            m_sequences.insert(id, sequence);
            moved = true;
        }
        if (const auto section = m_opening.value(id);
            !section.isEmpty() && std::ranges::any_of(entries, [&](const Shown& entry) { return entry.key == section; })) {
            m_opening.remove(id);
            m_picks.insert(id, section);
            moved = true;
        }
        const auto pick = m_picks.value(id);
        if (!pick.isEmpty() && std::ranges::none_of(entries, [&](const Shown& entry) { return entry.key == pick; })) {
            m_picks.remove(id);
            moved = true;
        }
    }
    const auto gone = [&ids](const QString& id) { return !ids.contains(id); };
    m_firstSeen.removeIf([&](const auto& entry) { return gone(entry.key()); });
    if (m_desktops.removeIf([&](const auto& entry) { return gone(entry.key()); }) || retired) {
        m_requests.removeIf([&](const auto& entry) {
            const auto& request = entry.value();
            if (request.asked != Asked::Desktop && request.asked != Asked::DesktopRead)
                return false;
            const auto desktop = m_desktops.constFind(request.sessionId);
            return desktop == m_desktops.cend() || desktop->incarnation != request.key;
        });
        emit desktopChanged();
    }
    m_opened.removeIf([&](const auto& entry) { return gone(entry.key()); });
    m_noticed.removeIf([&](const auto& entry) { return gone(entry.key()); });
    m_marks.removeIf([&](const auto& entry) { return gone(entry.key()); });
    if (m_sequences.removeIf([&](const auto& entry) { return gone(entry.key()); }) > 0)
        moved = true;
    m_picks.removeIf([&](const auto& entry) { return gone(entry.key()); });
    m_lastFiles.removeIf([&](const auto& entry) { return gone(entry.key()); });
    m_closed.removeIf([&](const auto& entry) { return gone(entry.key()); });
    m_opening.removeIf([&](const auto& entry) { return gone(entry.key()); });
    m_chosen.removeIf([&](const auto& entry) { return gone(entry.key()); });
    m_shelves.removeIf(gone);
    m_woken.removeIf(gone);
    m_shut.removeIf(gone);
    m_readings.removeIf([&](const auto& entry) { return gone(entry.value().sessionId); });
    for (const auto& id : QStringList(m_storedOrder)) {
        if (gone(id.section(QLatin1Char('\n'), 0, 0))) {
            m_stored.remove(id);
            m_storedOrder.removeOne(id);
        }
    }
    if (moved)
        touch();
}

QString CanvasModel::sectionOf(const QString& key)
{
    return key == browserItem || key == screenItem ? key : QStringLiteral("files");
}

QStringList CanvasModel::present(const QString& sessionId) const
{
    const auto entries = shown(sessionId);
    const auto is = [](const QString& key) { return [key](const Shown& entry) { return entry.key == key; }; };
    QStringList result;
    if (!std::ranges::all_of(entries, [](const Shown& entry) { return sectionOf(entry.key) != QStringLiteral("files"); }))
        result.append(QStringLiteral("files"));
    if (std::ranges::any_of(entries, is(browserItem)))
        result.append(browserItem);
    if (std::ranges::any_of(entries, is(screenItem)))
        result.append(screenItem);
    return result;
}

bool CanvasModel::showsScreen(const QString& sessionId) const
{
    const auto session = m_sessions.session(sessionId);
    return session && session->showsScreen;
}

quint64 CanvasModel::changedOf(const QString& sessionId, const QString& section) const
{
    quint64 newest = 0;
    for (const auto& entry : shown(sessionId)) {
        if (sectionOf(entry.key) == section)
            newest = std::max(newest, entry.changed);
    }
    return newest;
}

QString CanvasModel::current(const QString& sessionId) const
{
    const auto open = sections(sessionId);
    auto entries = shown(sessionId);
    entries.removeIf([&](const Shown& entry) { return !open.contains(sectionOf(entry.key)); });
    const auto pick = m_picks.value(sessionId);
    if (!pick.isEmpty() && std::ranges::any_of(entries, [&](const Shown& entry) { return entry.key == pick; }))
        return pick;
    const auto newest = std::ranges::max_element(entries, {}, &Shown::changed);
    return newest == entries.end() ? QString {} : newest->key;
}

void CanvasModel::pick(const QString& sessionId, const QString& key)
{
    const bool file = !key.isEmpty() && sectionOf(key) == QStringLiteral("files");
    if (m_picks.value(sessionId) == key && !(file && m_shelves.contains(sessionId)))
        return;
    m_picks.insert(sessionId, key);
    if (file) {
        m_lastFiles.insert(sessionId, key);
        m_shelves.remove(sessionId);
    }
    touch();
}

QStringList CanvasModel::sections(const QString& sessionId) const
{
    const auto closed = m_closed.value(sessionId);
    auto result = present(sessionId);
    result.removeIf([&](const QString& section) {
        return closed.contains(section) && changedOf(sessionId, section) <= closed.value(section);
    });
    return result;
}

bool CanvasModel::showsSomething(const QString& sessionId) const
{
    return !sections(sessionId).isEmpty();
}

QStringList CanvasModel::closedSections(const QString& sessionId) const
{
    const auto open = sections(sessionId);
    const auto there = present(sessionId);
    QStringList result;
    for (const auto& section : { QStringLiteral("files"), browserItem, screenItem }) {
        if (!open.contains(section)
            && (section == browserItem || there.contains(section) || (section == screenItem && showsScreen(sessionId))))
            result.append(section);
    }
    return result;
}

void CanvasModel::close(const QString& sessionId, const QString& section)
{
    settle(sessionId);
    m_closed[sessionId].insert(section, changedOf(sessionId, section));
    if (const auto pick = m_picks.value(sessionId); !pick.isEmpty() && sectionOf(pick) == section)
        m_picks.remove(sessionId);
    if (section == QStringLiteral("files"))
        m_shelves.remove(sessionId);
    else if (m_chosen.value(sessionId) == section)
        m_chosen.remove(sessionId);
    touch();
}

void CanvasModel::show(const QString& sessionId, const QString& section)
{
    if (section != QStringLiteral("files"))
        choose(sessionId, section);
    else
        m_chosen.remove(sessionId);
    display(sessionId, section);
}

void CanvasModel::choose(const QString& sessionId, const QString& section)
{
    m_chosen.insert(sessionId, section);
    emit videoChosen(sessionId, section);
}

bool CanvasModel::hostsSession(const QString& sessionId) const
{
    const auto session = m_sessions.session(sessionId);
    return session && session->kind == QStringLiteral("local");
}

bool CanvasModel::takeChoice(const QString& sessionId, const QString& section)
{
    if (m_chosen.value(sessionId) != section)
        return false;
    m_chosen.remove(sessionId);
    return true;
}

void CanvasModel::display(const QString& sessionId, const QString& section)
{
    settle(sessionId);
    m_shut.remove(sessionId);
    m_closed[sessionId].remove(section);
    if (section != QStringLiteral("files")) {
        m_picks.insert(sessionId, section);
    } else {
        const auto entries = shown(sessionId);
        const auto last = m_lastFiles.value(sessionId);
        auto files = entries;
        files.removeIf([](const Shown& entry) { return sectionOf(entry.key) != QStringLiteral("files"); });
        const auto newest = std::ranges::max_element(files, {}, &Shown::changed);
        if (std::ranges::any_of(files, [&](const Shown& entry) { return entry.key == last; }))
            m_picks.insert(sessionId, last);
        else if (newest != files.end())
            m_picks.insert(sessionId, newest->key);
        else
            m_picks.remove(sessionId);
    }
    touch();
}

void CanvasModel::open(const QString& sessionId, const QString& section)
{
    m_shut.remove(sessionId);
    if (!section.isEmpty()) {
        show(sessionId, section);
        return;
    }
    if (showsSomething(sessionId))
        return;
    const auto entries = shown(sessionId);
    if (const auto newest = std::ranges::max_element(entries, {}, &Shown::changed); newest != entries.end())
        display(sessionId, sectionOf(newest->key));
}

bool CanvasModel::showsShelf(const QString& sessionId) const
{
    return m_shelves.contains(sessionId);
}

void CanvasModel::showShelf(const QString& sessionId, bool shown)
{
    if (shown == m_shelves.contains(sessionId))
        return;
    if (shown)
        m_shelves.insert(sessionId);
    else
        m_shelves.remove(sessionId);
    touch();
}

void CanvasModel::openBrowser(const QString& sessionId)
{
    if (present(sessionId).contains(browserItem)) {
        show(sessionId, browserItem);
        return;
    }
    expect(sessionId, browserItem);
    wake(sessionId);
}

void CanvasModel::openScreen(const QString& sessionId)
{
    if (present(sessionId).contains(screenItem)) {
        show(sessionId, screenItem);
        return;
    }
    expect(sessionId, screenItem);
    if (const auto error = ask(Asked::Act, sessionId, { { QStringLiteral("type"), QStringLiteral("showScreen") } });
        !error.isEmpty())
        emit problem(error);
}

QVariantMap CanvasModel::desktopWindows() const
{
    QVariantMap result;
    for (auto it = m_desktops.cbegin(); it != m_desktops.cend(); ++it) {
        if (!it->state.isEmpty())
            result.insert(it.key(), it->state);
    }
    return result;
}

QString CanvasModel::controlledSession() const
{
    for (auto it = m_desktops.cbegin(); it != m_desktops.cend(); ++it) {
        if (hostsSession(it.key()) && !it->state.value(QStringLiteral("run")).toString().isEmpty())
            return it.key();
    }
    return {};
}

void CanvasModel::readDesktop(const QString& id, Desktop& desktop)
{
    if (desktop.reading || desktop.revision <= number(desktop.state.value(QStringLiteral("revision"))))
        return;
    const auto error = ask(Asked::DesktopRead, id,
        { { QStringLiteral("type"), QStringLiteral("desktop") },
            { QStringLiteral("intent"), QJsonObject { { QStringLiteral("do"), QStringLiteral("state") } } } },
        desktop.incarnation);
    if (error.isEmpty())
        desktop.reading = desktop.revision;
    else
        retryDesktop(id, desktop, error);
}

void CanvasModel::retryDesktop(const QString& id, Desktop& desktop, const QString& error)
{
    if (desktop.revision <= number(desktop.state.value(QStringLiteral("revision"))))
        return;
    if (desktop.retried == desktop.revision) {
        if (!error.isEmpty())
            emit problem(error);
        return;
    }
    desktop.retried = desktop.revision;
    QTimer::singleShot(1000, this, [this, id, incarnation = desktop.incarnation, revision = desktop.revision] {
        auto current = m_desktops.find(id);
        if (current != m_desktops.end() && current->incarnation == incarnation && current->revision == revision
            && current->retried == revision)
            readDesktop(id, *current);
    });
}

void CanvasModel::desktopIntent(const QString& sessionId, const QVariantMap& intent)
{
    const auto session = m_sessions.session(sessionId);
    const auto desktop = m_desktops.constFind(sessionId);
    if (!session || !windowRevision(*session) || desktop == m_desktops.cend()
        || desktop->incarnation != session->incarnationId
        || desktop->state.value(QStringLiteral("run")) != intent.value(QStringLiteral("run")))
        return;
    const auto error = ask(Asked::Desktop, sessionId,
        { { QStringLiteral("type"), QStringLiteral("desktop") },
            { QStringLiteral("intent"), QJsonObject::fromVariantMap(intent) } },
        session->incarnationId);
    if (!error.isEmpty())
        emit problem(error);
}

void CanvasModel::expect(const QString& sessionId, const QString& section)
{
    m_shut.remove(sessionId);
    m_closed[sessionId].remove(section);
    m_opening.insert(sessionId, section);
    choose(sessionId, section);
    touch();
}

bool CanvasModel::opens(const QString& sessionId) const
{
    return m_opening.contains(sessionId);
}

bool CanvasModel::holds(const QString& sessionId, const QString& key) const
{
    return std::ranges::any_of(shown(sessionId), [&](const Shown& entry) { return entry.key == key; });
}

QString CanvasModel::shownAt(const QString& sessionId, const QString& link) const
{
    const auto session = m_sessions.session(sessionId);
    if (!session)
        return {};
    QStringList files;
    for (const auto& item : session->canvas.value(QStringLiteral("items")).toList())
        files.append(item.toMap().value(QStringLiteral("key")).toString());
    QStringList tabs;
    for (const auto& tab : session->canvas.value(browserItem).toMap().value(QStringLiteral("tabs")).toList())
        tabs.append(tab.toMap().value(QStringLiteral("url")).toString());
    const auto address = link.toUtf8();
    const auto home = session->canvas.value(QStringLiteral("home")).toString().toUtf8();
    const auto keys = files.join(u'\n').toUtf8();
    const auto pages = tabs.join(u'\n').toUtf8();
    QByteArray key(4096, Qt::Uninitialized);
    const auto find = [&] {
        return kodosi_canvas_link(reinterpret_cast<const uint8_t*>(address.constData()), static_cast<uintptr_t>(address.size()),
            reinterpret_cast<const uint8_t*>(home.constData()), static_cast<uintptr_t>(home.size()),
            reinterpret_cast<const uint8_t*>(keys.constData()), static_cast<uintptr_t>(keys.size()),
            reinterpret_cast<const uint8_t*>(pages.constData()), static_cast<uintptr_t>(pages.size()),
            reinterpret_cast<uint8_t*>(key.data()), static_cast<uintptr_t>(key.size()));
    };
    auto length = find();
    if (length > key.size()) {
        key.resize(static_cast<qsizetype>(length));
        length = find();
    }
    if (length <= 0 || length > key.size())
        return {};
    return QString::fromUtf8(key.first(static_cast<qsizetype>(length)));
}

bool CanvasModel::isNew(const QString& sessionId, const QString& key) const
{
    const auto entries = shown(sessionId);
    const auto entry = std::ranges::find(entries, key, &Shown::key);
    if (entry == entries.end())
        return false;
    const auto marks = m_marks.value(sessionId);
    return entry->changed > (marks.contains(key) ? marks.value(key) : m_firstSeen.value(sessionId));
}

bool CanvasModel::hasNews(const QString& sessionId) const
{
    return std::ranges::any_of(shown(sessionId), [&](const Shown& entry) { return isNew(sessionId, entry.key); });
}

void CanvasModel::saw(const QString& sessionId, const QString& key)
{
    if (!m_picks.contains(sessionId) && !key.isEmpty())
        m_picks.insert(sessionId, key);
    if (!isNew(sessionId, key))
        return;
    const auto entries = shown(sessionId);
    m_marks[sessionId].insert(key, std::ranges::find(entries, key, &Shown::key)->changed);
    touch();
}

QList<CanvasModel::News> CanvasModel::news(const QString& sessionId)
{
    const auto entries = shown(sessionId);
    QList<std::pair<quint64, News>> found;
    const auto take = [&](const QString& name, QHash<QString, quint64>& acted, bool shown) {
        const auto mark = this->mark(sessionId, name);
        if (!mark || mark->at <= acted.value(sessionId, m_started))
            return;
        acted.insert(sessionId, mark->at);
        if (std::ranges::find(entries, mark->key, &Shown::key) == entries.end())
            return;
        if (shown)
            m_shut.remove(sessionId);
        found.append({ mark->at, News { shown, mark->key } });
    };
    take(QStringLiteral("open"), m_opened, true);
    take(QStringLiteral("change"), m_noticed, false);
    std::ranges::sort(found, {}, &std::pair<quint64, News>::first);
    QList<News> result;
    for (const auto& [at, news] : found)
        result.append(news);
    return result;
}

void CanvasModel::reveal(const QString& sessionId, const QString& key)
{
    settle(sessionId);
    m_shut.remove(sessionId);
    m_closed[sessionId].remove(sectionOf(key));
    pick(sessionId, key);
    touch();
}

void CanvasModel::closeCanvas(const QString& sessionId)
{
    m_shut.insert(sessionId);
    m_chosen.remove(sessionId);
}

bool CanvasModel::isShut(const QString& sessionId) const
{
    return m_shut.contains(sessionId);
}

void CanvasModel::settle(const QString& sessionId)
{
    if (const auto show = mark(sessionId, QStringLiteral("open")))
        m_opened.insert(sessionId, std::max(m_opened.value(sessionId, m_started), show->at));
    if (const auto change = mark(sessionId, QStringLiteral("change")))
        m_noticed.insert(sessionId, std::max(m_noticed.value(sessionId, m_started), change->at));
}

void CanvasModel::remove(const QString& sessionId, const QString& key)
{
    if (const auto error = ask(Asked::Remove, sessionId,
            { { QStringLiteral("type"), QStringLiteral("remove") },
                { QStringLiteral("keys"), QJsonArray { key } } },
            key);
        !error.isEmpty())
        emit problem(error);
}

void CanvasModel::removeAll(const QString& sessionId)
{
    if (const auto error = ask(Asked::Remove, sessionId,
            { { QStringLiteral("type"), QStringLiteral("remove") }, { QStringLiteral("keys"), QJsonArray {} } }, {});
        !error.isEmpty())
        emit problem(error);
}

void CanvasModel::trash(const QString& sessionId, const QString& key)
{
    if (const auto error = ask(Asked::Remove, sessionId,
            { { QStringLiteral("type"), QStringLiteral("trash") }, { QStringLiteral("key"), key } }, key);
        !error.isEmpty())
        emit problem(error);
}

QString CanvasModel::question(const QString& sessionId, const QString& key, const QString& words) const
{
    if (key == screenItem)
        return about(tr("the screen of this computer"), words);
    if (key != browserItem)
        return about(key, words);
    const auto session = m_sessions.session(sessionId);
    QString place = tr("the shared browser");
    for (const auto& value : session ? session->canvas.value(QStringLiteral("browser")).toMap().value(QStringLiteral("tabs")).toList()
                                     : QVariantList {}) {
        if (const auto tab = value.toMap(); tab.value(QStringLiteral("active")).toBool())
            place = tab.value(QStringLiteral("url")).toString();
    }
    return about(place, words);
}

QString CanvasModel::about(const QString& place, const QString& words)
{
    auto line = oneLine(words);
    if (line.size() > mostWords)
        line.truncate(line.at(mostWords - 1).isHighSurrogate() ? mostWords - 1 : mostWords);
    const auto shown = writtenOut(place);
    return line.isEmpty() ? tr("About %1: ").arg(shown) : tr("About %1: \"%2\" ").arg(shown, line);
}

void CanvasModel::follow(const QString& sessionId, const QUrl& link)
{
    const auto session = m_sessions.session(sessionId);
    const auto elsewhere = session && session->kind != QStringLiteral("local")
        ? SessionCatalogModel::computerOf(*session)
        : QString();
    const auto decision = decideLink(link.toString(QUrl::FullyEncoded), elsewhere);
    switch (decision.action) {
    case LinkDecision::Action::Open:
        QDesktopServices::openUrl(decision.url);
        return;
    case LinkDecision::Action::Ask:
        emit linkQuestionRequested(sessionId, decision.url, decision.shown);
        return;
    case LinkDecision::Action::Refuse:
        emit linkRefused(sessionId, decision.shown, decision.reason);
        return;
    }
}

bool CanvasModel::load(const QString& sessionId, const QString& key)
{
    const auto item = this->item(sessionId, key);
    if (item.isEmpty() || item.value(QStringLiteral("missing")).toBool())
        return false;
    const auto id = storedId(sessionId, key);
    if (const auto found = m_stored.constFind(id);
        found != m_stored.cend() && found->revision >= number(item.value(QStringLiteral("revision")))) {
        m_storedOrder.removeOne(id);
        m_storedOrder.append(id);
        return true;
    }
    read(sessionId, key, false);
    return false;
}

void CanvasModel::read(const QString& sessionId, const QString& key, bool copy)
{
    const auto id = storedId(sessionId, key);
    if (const auto found = m_readings.find(id); found != m_readings.end()) {
        found->copy = found->copy || copy;
        return;
    }
    m_readings.insert(id,
        { sessionId, key, number(item(sessionId, key).value(QStringLiteral("revision"))), {}, std::nullopt, 0, copy });
    askPart(id);
}

void CanvasModel::askPart(const QString& id)
{
    const auto& reading = m_readings[id];
    const auto error = ask(Asked::Read, reading.sessionId,
        { { QStringLiteral("type"), QStringLiteral("read") }, { QStringLiteral("key"), reading.key },
            { QStringLiteral("revision"), static_cast<qint64>(reading.revision) },
            { QStringLiteral("offset"), reading.data.size() } },
        reading.key);
    if (!error.isEmpty())
        endReading(id, error);
}

void CanvasModel::receivePart(const Request& request, const QJsonObject& answer)
{
    const auto id = storedId(request.sessionId, request.key);
    const auto found = m_readings.find(id);
    if (found == m_readings.end())
        return;
    auto& reading = *found;
    const auto kind = answer.value(QStringLiteral("answer")).toString();
    if (kind == QStringLiteral("stale")) {
        const auto newer = answer.value(QStringLiteral("revision")).toInteger(-1);
        if (newer < 0 || ++reading.rounds >= mostRounds) {
            endReading(id, tr("This item kept changing while Kodosi read it."));
            return;
        }
        reading.revision = static_cast<quint64>(newer);
        reading.data.clear();
        reading.total.reset();
        askPart(id);
        return;
    }
    const auto offset = answer.value(QStringLiteral("offset")).toInteger(-1);
    const auto total = answer.value(QStringLiteral("total")).toInteger(-1);
    const auto part = decoded(answer.value(QStringLiteral("data")));
    if (kind != QStringLiteral("part") || answer.value(QStringLiteral("key")).toString() != reading.key
        || answer.value(QStringLiteral("revision")).toInteger(-1) != static_cast<qint64>(reading.revision)
        || offset != reading.data.size() || total < 0 || total > mostItemBytes
        || (reading.total && *reading.total != static_cast<quint64>(total)) || !part
        || reading.data.size() + part->size() > total || (part->isEmpty() && total != reading.data.size())) {
        endReading(id, tr("Kodosi got a canvas answer it cannot read."));
        return;
    }
    reading.data += *part;
    reading.total = static_cast<quint64>(total);
    if (reading.data.size() < total) {
        askPart(id);
        return;
    }
    const auto done = m_readings.take(id);
    store(id, done.revision, done.data);
    emit loaded(done.sessionId, done.key);
    if (done.copy)
        emit copyReady(item(done.sessionId, done.key).value(QStringLiteral("name")).toString(), done.data);
}

void CanvasModel::endReading(const QString& id, const QString& failure)
{
    const auto reading = m_readings.take(id);
    emit failed(reading.sessionId, reading.key, failure);
    if (reading.copy)
        emit problem(failure);
}

void CanvasModel::store(const QString& id, quint64 revision, QByteArray data)
{
    m_storedOrder.removeOne(id);
    m_stored.insert(id, { revision, std::move(data) });
    m_storedOrder.append(id);
    qsizetype bytes = 0;
    for (const auto& stored : std::as_const(m_stored))
        bytes += stored.data.size();
    while (bytes > mostStoredBytes && m_storedOrder.size() > 1)
        bytes -= m_stored.take(m_storedOrder.takeFirst()).data.size();
}

std::optional<QByteArray> CanvasModel::stored(const QString& sessionId, const QString& key) const
{
    const auto found = m_stored.constFind(storedId(sessionId, key));
    return found == m_stored.cend() ? std::nullopt : std::optional(found->data);
}

int CanvasModel::publish(const QString& sessionId, const QString& key)
{
    const auto source = storedId(sessionId, key);
    const auto content = m_stored.constFind(source);
    if (content == m_stored.cend())
        return 0;
    const auto shown = std::ranges::find_if(m_published, [&](const Published& page) {
        return page.source == source && page.revision == content->revision;
    });
    auto page = shown == m_published.end() ? Published { ++m_publishedCount, source, content->revision, {}, content->data }
                                           : *shown;
    if (shown != m_published.end())
        m_published.erase(shown);
    page.type = item(sessionId, key).value(QStringLiteral("kind")).toString() == QStringLiteral("pdf")
        ? QByteArrayLiteral("application/pdf")
        : QByteArrayLiteral("text/html;charset=utf-8");
    m_published.append(std::move(page));
    while (m_published.size() > mostPublished)
        m_published.removeFirst();
    return m_published.last().number;
}

QString CanvasModel::pageAddress(const QString& sessionId, const QString& key)
{
    const auto number = publish(sessionId, key);
    return number == 0 ? QString {} : QStringLiteral("%1://page/%2").arg(pageScheme, QString::number(number));
}

QString CanvasModel::pictureAddress(const QString& sessionId, const QString& key)
{
    const auto number = publish(sessionId, key);
    return number == 0 ? QString {} : QStringLiteral("image://canvas/item/%1").arg(number);
}

std::optional<QByteArray> CanvasModel::published(int number) const
{
    const auto found = std::ranges::find(m_published, number, &Published::number);
    return found == m_published.end() ? std::nullopt : std::optional(found->data);
}

std::optional<std::pair<QByteArray, QByteArray>> CanvasModel::published(const QUrl& address) const
{
    const auto path = address.path();
    if (address.scheme() != pageScheme || address.host() != QStringLiteral("page") || !path.startsWith(QLatin1Char('/')))
        return std::nullopt;
    bool valid = false;
    const auto number = path.mid(1).toInt(&valid);
    const auto found = std::ranges::find(m_published, number, &Published::number);
    if (!valid || found == m_published.end())
        return std::nullopt;
    return std::pair(found->type, found->data);
}

void CanvasModel::saveCopy(const QString& sessionId, const QString& key)
{
    const auto item = this->item(sessionId, key);
    if (item.isEmpty())
        return;
    const auto found = m_stored.constFind(storedId(sessionId, key));
    if (found != m_stored.cend() && found->revision >= number(item.value(QStringLiteral("revision"))))
        emit copyReady(item.value(QStringLiteral("name")).toString(), found->data);
    else
        read(sessionId, key, true);
}

bool CanvasModel::attach(const QString& sessionId, const QUrl& file)
{
    return attach(file, { Asked::Attach, sessionId, {}, now() });
}

void CanvasModel::giveFiles(const QString& sessionId, const QString& chooser, const QList<QUrl>& files)
{
    if (files.isEmpty()) {
        emit filesGiven(sessionId, chooser, {});
        return;
    }
    auto giving = std::make_shared<Giving>(chooser, QStringList(files.size()), files.size());
    for (qsizetype i = 0; i < files.size(); ++i) {
        const Request request { Asked::Give, sessionId, {}, now(), giving, i };
        if (!attach(files.at(i), request))
            gave(request, {});
    }
}

void CanvasModel::gave(const Request& request, const QString& key)
{
    auto& giving = *request.giving;
    giving.keys[request.position] = key;
    if (--giving.waiting == 0)
        emit filesGiven(request.sessionId, giving.chooser, giving.keys.contains(QString {}) ? QStringList {} : giving.keys);
}

bool CanvasModel::attach(const QUrl& file, const Request& request)
{
    if (!file.isLocalFile()) {
        emit problem(unreadableFile());
        return false;
    }
    const auto id = QUuid::createUuidV7().toString(QUuid::WithoutBraces);
    const QJsonObject command { { QStringLiteral("type"), QStringLiteral("canvas.attach") },
        { QStringLiteral("requestId"), id }, { QStringLiteral("sessionId"), request.sessionId },
        { QStringLiteral("path"), QDir::toNativeSeparators(file.toLocalFile()) },
        { QStringLiteral("page"), request.asked == Asked::Give } };
    if (const auto sent = m_commands.send(QJsonDocument(command).toJson(QJsonDocument::Compact)); !sent) {
        emit problem(sent.error().message);
        return false;
    }
    m_requests.insert(id, request);
    return true;
}

void CanvasModel::openBrowserSettings()
{
    m_browserDone.clear();
    m_browserProblem.clear();
    emit browserChanged();
    askBrowserStatus();
}

void CanvasModel::refreshBrowser()
{
    askBrowserStatus();
}

void CanvasModel::askBrowserStatus()
{
    m_browserStatusRequest = QUuid::createUuidV7().toString(QUuid::WithoutBraces);
    const QJsonObject fields { { QStringLiteral("type"), QStringLiteral("browser.status") },
        { QStringLiteral("requestId"), m_browserStatusRequest } };
    if (const auto sent = m_commands.send(QJsonDocument(fields).toJson(QJsonDocument::Compact)); !sent) {
        m_browserStatusRequest.clear();
        m_browserProblem = sent.error().message;
        emit browserChanged();
    }
}

void CanvasModel::browserStep(const QString& key, const QString& type, QJsonObject fields)
{
    if (!m_browserWork.isEmpty())
        return;
    m_browserStepRequest = QUuid::createUuidV7().toString(QUuid::WithoutBraces);
    m_browserWork = key;
    m_browserProblem.clear();
    fields.insert(QStringLiteral("type"), type);
    fields.insert(QStringLiteral("requestId"), m_browserStepRequest);
    if (const auto sent = m_commands.send(QJsonDocument(fields).toJson(QJsonDocument::Compact)); !sent) {
        m_browserStepRequest.clear();
        m_browserWork.clear();
        m_browserProblem = sent.error().message;
    }
    emit browserChanged();
}

void CanvasModel::getBrowser()
{
    if (!m_browserWork.isEmpty())
        return;
    m_browserChecked = m_browserEngine;
    m_browserDone.remove(QStringLiteral("engine"));
    browserStep(QStringLiteral("engine"), QStringLiteral("browser.get"));
}

void CanvasModel::copySignIns(const QString& source, const QString& domain, bool allSites)
{
    if (!m_browserWork.isEmpty() || (!allSites && domain.trimmed().isEmpty()))
        return;
    const auto scope = allSites ? QJsonValue(QStringLiteral("all")) : QJsonValue(QJsonObject { { QStringLiteral("site"), domain } });
    m_browserDone.remove(source);
    browserStep(source, QStringLiteral("browser.copy"), { { QStringLiteral("name"), source }, { QStringLiteral("scope"), scope } });
}

void CanvasModel::forgetSignIns()
{
    browserStep(QStringLiteral("forget"), QStringLiteral("browser.forget"));
}

void CanvasModel::removeBrowsingData()
{
    browserStep(QStringLiteral("clear"), QStringLiteral("browser.clear"));
}

void CanvasModel::setBrowserPrivacy(
    bool formPredictions, bool crossSiteCookies, bool adblock, const QStringList& excludedHosts)
{
    if (!m_browserWork.isEmpty())
        return;
    m_browserFormPredictions = formPredictions;
    m_browserCrossSiteCookies = crossSiteCookies;
    m_browserAdblock = adblock;
    m_browserExcludedHosts = excludedHosts;
    QJsonArray excluded;
    for (const auto& host : excludedHosts)
        excluded.append(host);
    browserStep(QStringLiteral("privacy"), QStringLiteral("browser.set"),
        { { QStringLiteral("formPredictions"), formPredictions },
            { QStringLiteral("crossSiteCookies"), crossSiteCookies },
            { QStringLiteral("adblock"), adblock },
            { QStringLiteral("excludedHosts"), excluded } });
}

void CanvasModel::applyBrowser(const QJsonObject& event)
{
    const auto request = event.value(QStringLiteral("requestId")).toString();
    if (request.isEmpty() || (request != m_browserStatusRequest && request != m_browserStepRequest))
        return;
    const auto failed = event.value(QStringLiteral("type")).toString() == QStringLiteral("browser.error");
    if (failed)
        m_browserProblem = event.value(QStringLiteral("message")).toString();
    if (request == m_browserStatusRequest) {
        m_browserStatusRequest.clear();
        if (!failed) {
            m_browserSources.clear();
            const auto sources = event.value(QStringLiteral("sources")).toArray();
            for (const auto& source : sources)
                m_browserSources.append(source.toObject().value(QStringLiteral("name")).toString());
            m_browserSites = event.value(QStringLiteral("sites")).toInt();
            m_browserEngine = event.value(QStringLiteral("engine")).toString();
            const auto getting = event.value(QStringLiteral("getting"));
            m_browserGetting = getting.isDouble() ? getting.toInt() : -1;
            m_browserFormPredictions = event.value(QStringLiteral("formPredictions")).toBool();
            m_browserCrossSiteCookies = event.value(QStringLiteral("crossSiteCookies")).toBool();
            m_browserAdblock = event.value(QStringLiteral("adblock")).toBool(true);
            m_browserExcludedHosts.clear();
            const auto excluded = event.value(QStringLiteral("excludedHosts")).toArray();
            for (const auto& host : excluded)
                m_browserExcludedHosts.append(host.toString());
            m_browserKnown = true;
            if (m_browserChecked && m_browserWork.isEmpty()) {
                if (!m_browserChecked->isEmpty() && *m_browserChecked == m_browserEngine)
                    m_browserDone.insert(QStringLiteral("engine"), tr("Up to date"));
                m_browserChecked.reset();
            }
        }
        emit browserChanged();
        return;
    }
    m_browserStepRequest.clear();
    const auto key = std::exchange(m_browserWork, {});
    const auto operation = event.value(QStringLiteral("operation")).toString();
    if (failed)
        m_browserChecked.reset();
    if (!failed && operation == QStringLiteral("browser.copy")) {
        m_browserDone.insert(key, tr("Copied for %n sites", nullptr, event.value(QStringLiteral("sites")).toInt()));
    } else if (!failed && operation != QStringLiteral("browser.get")) {
        m_browserDone.clear();
        if (operation == QStringLiteral("browser.clear"))
            m_browserDone.insert(key, tr("Removed"));
    }
    emit browserChanged();
    askBrowserStatus();
}

void CanvasModel::refreshScreenSharing()
{
    askScreen(QStringLiteral("screen.status"));
}

void CanvasModel::shareScreen(bool allowed)
{
    m_screenSharing.insert(QStringLiteral("allowed"), allowed);
    emit screenSharingChanged();
    askScreen(QStringLiteral("screen.allow"), { { QStringLiteral("allowed"), allowed } });
}

void CanvasModel::askScreen(const QString& type, QJsonObject fields)
{
    const auto request = QUuid::createUuidV7().toString(QUuid::WithoutBraces);
    fields.insert(QStringLiteral("type"), type);
    fields.insert(QStringLiteral("requestId"), request);
    if (const auto sent = m_commands.send(QJsonDocument(fields).toJson(QJsonDocument::Compact)); !sent) {
        m_screenProblem = sent.error().message;
        emit screenSharingChanged();
        return;
    }
    m_screenRequests.insert(request, type);
}

void CanvasModel::applyScreen(const QJsonObject& event)
{
    const auto asked = m_screenRequests.take(event.value(QStringLiteral("requestId")).toString());
    if (asked.isEmpty())
        return;
    if (event.value(QStringLiteral("type")).toString() == QStringLiteral("screen.error")) {
        m_screenProblem = event.value(QStringLiteral("message")).toString();
        emit screenSharingChanged();
        if (asked == QStringLiteral("screen.allow"))
            refreshScreenSharing();
        return;
    }
    m_screenProblem.clear();
    m_screenSharing = { { QStringLiteral("allowed"), event.value(QStringLiteral("allowed")).toBool() },
        { QStringLiteral("available"), event.value(QStringLiteral("available")).toBool() } };
    if (const auto access = event.value(QStringLiteral("access")); access.isObject())
        m_screenSharing.insert(QStringLiteral("access"), access.toObject().toVariantMap());
    emit screenSharingChanged();
}

void CanvasModel::act(const QString& sessionId, const QVariantMap& action)
{
    if (const auto error = ask(Asked::Act, sessionId,
            { { QStringLiteral("type"), QStringLiteral("act") },
                { QStringLiteral("action"), QJsonObject::fromVariantMap(action) } });
        !error.isEmpty())
        emit problem(error);
}

void CanvasModel::wake(const QString& sessionId)
{
    act(sessionId, { { QStringLiteral("do"), QStringLiteral("wake") } });
}

void CanvasModel::wakeAsleep(const QString& sessionId)
{
    const auto session = m_sessions.session(sessionId);
    const auto browser = session ? session->canvas.value(browserItem).toMap() : QVariantMap {};
    if (browser.value(QStringLiteral("state")).toString() != QStringLiteral("asleep")
        || !browser.value(QStringLiteral("problem")).toString().isEmpty() || m_woken.contains(sessionId))
        return;
    m_woken.insert(sessionId);
    if (const auto error = ask(Asked::Wake, sessionId,
            { { QStringLiteral("type"), QStringLiteral("act") },
                { QStringLiteral("action"), QJsonObject { { QStringLiteral("do"), QStringLiteral("wake") } } } });
        !error.isEmpty())
        m_woken.remove(sessionId);
}

std::optional<QPointF> CanvasModel::browserPoint(QPointF point, QSizeF view, QSizeF browser, bool clamped)
{
    if (browser.width() <= 0 || browser.height() <= 0 || view.width() <= 0 || view.height() <= 0)
        return std::nullopt;
    const auto fit = std::min(view.width() / browser.width(), view.height() / browser.height());
    const QPointF origin((view.width() - browser.width() * fit) / 2, (view.height() - browser.height() * fit) / 2);
    auto x = (point.x() - origin.x()) / fit;
    auto y = (point.y() - origin.y()) / fit;
    if (clamped) {
        x = std::clamp(x, 0.0, std::nextafter(browser.width(), 0.0));
        y = std::clamp(y, 0.0, std::nextafter(browser.height(), 0.0));
    }
    if (x < 0 || y < 0 || x >= browser.width() || y >= browser.height())
        return std::nullopt;
    return QPointF(x, y);
}

std::optional<QPointF> CanvasModel::pointInView(QPointF point, QSizeF view, QSizeF browser)
{
    if (browser.width() <= 0 || browser.height() <= 0 || view.width() <= 0 || view.height() <= 0)
        return std::nullopt;
    const auto fit = std::min(view.width() / browser.width(), view.height() / browser.height());
    const QPointF origin((view.width() - browser.width() * fit) / 2, (view.height() - browser.height() * fit) / 2);
    return QPointF(origin.x() + point.x() * fit, origin.y() + point.y() * fit);
}

std::optional<CanvasModel::ViewerKey> CanvasModel::viewerKey(int key)
{
    if (key >= Qt::Key_A && key <= Qt::Key_Z)
        return ViewerKey { QStringLiteral("Key") + QChar(u'A' + (key - Qt::Key_A)), {}, 65 + key - Qt::Key_A };
    if (key >= Qt::Key_0 && key <= Qt::Key_9)
        return ViewerKey { QStringLiteral("Digit") + QChar(u'0' + (key - Qt::Key_0)), {}, 48 + key - Qt::Key_0 };
    if (key >= Qt::Key_F1 && key <= Qt::Key_F12) {
        const auto name = QStringLiteral("F%1").arg(key - Qt::Key_F1 + 1);
        return ViewerKey { name, name, 112 + key - Qt::Key_F1 };
    }
    struct Entry {
        int key;
        const char16_t* code;
        const char16_t* named;
        int windows;
    };
    static constexpr std::array entries {
        Entry { Qt::Key_Exclam, u"Digit1", nullptr, 49 }, Entry { Qt::Key_At, u"Digit2", nullptr, 50 },
        Entry { Qt::Key_NumberSign, u"Digit3", nullptr, 51 }, Entry { Qt::Key_Dollar, u"Digit4", nullptr, 52 },
        Entry { Qt::Key_Percent, u"Digit5", nullptr, 53 }, Entry { Qt::Key_AsciiCircum, u"Digit6", nullptr, 54 },
        Entry { Qt::Key_Ampersand, u"Digit7", nullptr, 55 }, Entry { Qt::Key_Asterisk, u"Digit8", nullptr, 56 },
        Entry { Qt::Key_ParenLeft, u"Digit9", nullptr, 57 }, Entry { Qt::Key_ParenRight, u"Digit0", nullptr, 48 },
        Entry { Qt::Key_Minus, u"Minus", nullptr, 189 }, Entry { Qt::Key_Underscore, u"Minus", nullptr, 189 },
        Entry { Qt::Key_Equal, u"Equal", nullptr, 187 }, Entry { Qt::Key_Plus, u"Equal", nullptr, 187 },
        Entry { Qt::Key_BracketLeft, u"BracketLeft", nullptr, 219 }, Entry { Qt::Key_BraceLeft, u"BracketLeft", nullptr, 219 },
        Entry { Qt::Key_BracketRight, u"BracketRight", nullptr, 221 },
        Entry { Qt::Key_BraceRight, u"BracketRight", nullptr, 221 }, Entry { Qt::Key_Backslash, u"Backslash", nullptr, 220 },
        Entry { Qt::Key_Bar, u"Backslash", nullptr, 220 }, Entry { Qt::Key_Semicolon, u"Semicolon", nullptr, 186 },
        Entry { Qt::Key_Colon, u"Semicolon", nullptr, 186 }, Entry { Qt::Key_Apostrophe, u"Quote", nullptr, 222 },
        Entry { Qt::Key_QuoteDbl, u"Quote", nullptr, 222 }, Entry { Qt::Key_QuoteLeft, u"Backquote", nullptr, 192 },
        Entry { Qt::Key_AsciiTilde, u"Backquote", nullptr, 192 }, Entry { Qt::Key_Comma, u"Comma", nullptr, 188 },
        Entry { Qt::Key_Less, u"Comma", nullptr, 188 }, Entry { Qt::Key_Period, u"Period", nullptr, 190 },
        Entry { Qt::Key_Greater, u"Period", nullptr, 190 }, Entry { Qt::Key_Slash, u"Slash", nullptr, 191 },
        Entry { Qt::Key_Question, u"Slash", nullptr, 191 }, Entry { Qt::Key_Return, u"Enter", u"Enter", 13 },
        Entry { Qt::Key_Enter, u"NumpadEnter", u"Enter", 13 }, Entry { Qt::Key_Escape, u"Escape", u"Escape", 27 },
        Entry { Qt::Key_Backspace, u"Backspace", u"Backspace", 8 }, Entry { Qt::Key_Tab, u"Tab", u"Tab", 9 },
        Entry { Qt::Key_Backtab, u"Tab", u"Tab", 9 }, Entry { Qt::Key_Space, u"Space", u" ", 32 },
        Entry { Qt::Key_Insert, u"Insert", u"Insert", 45 }, Entry { Qt::Key_Delete, u"Delete", u"Delete", 46 },
        Entry { Qt::Key_Home, u"Home", u"Home", 36 }, Entry { Qt::Key_End, u"End", u"End", 35 },
        Entry { Qt::Key_PageUp, u"PageUp", u"PageUp", 33 }, Entry { Qt::Key_PageDown, u"PageDown", u"PageDown", 34 },
        Entry { Qt::Key_Left, u"ArrowLeft", u"ArrowLeft", 37 }, Entry { Qt::Key_Up, u"ArrowUp", u"ArrowUp", 38 },
        Entry { Qt::Key_Right, u"ArrowRight", u"ArrowRight", 39 }, Entry { Qt::Key_Down, u"ArrowDown", u"ArrowDown", 40 },
    };
    const auto found = std::ranges::find(entries, key, &Entry::key);
    if (found == entries.end())
        return std::nullopt;
    return ViewerKey { QString::fromUtf16(found->code), found->named ? QString::fromUtf16(found->named) : QString {},
        found->windows };
}

QString CanvasModel::ask(Asked asked, const QString& sessionId, QJsonObject request, const QString& key)
{
    const auto id = QUuid::createUuidV7().toString(QUuid::WithoutBraces);
    const QJsonObject command { { QStringLiteral("type"), QStringLiteral("canvas.request") },
        { QStringLiteral("requestId"), id }, { QStringLiteral("sessionId"), sessionId },
        { QStringLiteral("request"), request } };
    if (const auto sent = m_commands.send(QJsonDocument(command).toJson(QJsonDocument::Compact)); !sent)
        return sent.error().message;
    m_requests.insert(id, { asked, sessionId, key, now() });
    return {};
}

void CanvasModel::apply(const QJsonObject& event)
{
    const auto type = event.value(QStringLiteral("type")).toString();
    const auto found = m_requests.constFind(event.value(QStringLiteral("requestId")).toString());
    if ((type != QStringLiteral("canvas.result") && type != QStringLiteral("canvas.error")) || found == m_requests.cend())
        return;
    const auto request = *found;
    m_requests.erase(found);
    const bool failed = type == QStringLiteral("canvas.error");
    const auto message = event.value(QStringLiteral("message")).toString();
    const auto answer = event.value(QStringLiteral("answer")).toObject();
    switch (request.asked) {
    case Asked::Desktop:
    case Asked::DesktopRead: {
        auto desktop = m_desktops.find(request.sessionId);
        if (desktop == m_desktops.end() || desktop->incarnation != request.key)
            return;
        const auto read = request.asked == Asked::DesktopRead ? std::exchange(desktop->reading, 0) : 0;
        const auto state = answer.value(QStringLiteral("state")).toObject().toVariantMap();
        const auto revision = number(state.value(QStringLiteral("revision")));
        if (!failed && revision >= desktop->revision && revision >= number(desktop->state.value(QStringLiteral("revision")))
            && state != desktop->state) {
            desktop->state = state;
            emit desktopChanged();
        } else if (read && read != desktop->revision) {
            readDesktop(request.sessionId, *desktop);
        } else if (read) {
            retryDesktop(request.sessionId, *desktop, message);
        } else if (failed) {
            emit problem(message);
        }
        return;
    }
    case Asked::Read:
        if (failed)
            endReading(storedId(request.sessionId, request.key), message);
        else
            receivePart(request, answer);
        return;
    case Asked::Act:
        if (failed && m_opening.remove(request.sessionId)) {
            m_chosen.remove(request.sessionId);
            emit problem(message);
            touch();
        } else if (failed) {
            emit problem(message);
        }
        return;
    case Asked::Wake:
        return;
    case Asked::Remove:
        if (failed)
            emit problem(message);
        return;
    case Asked::Attach:
        if (failed) {
            emit problem(message);
        } else {
            show(request.sessionId, QStringLiteral("files"));
            pick(request.sessionId, answer.value(QStringLiteral("key")).toString());
        }
        return;
    case Asked::Give:
        if (failed)
            emit problem(message);
        gave(request, failed ? QString() : answer.value(QStringLiteral("key")).toString());
        return;
    }
}

void CanvasModel::abandonPending(const QString& message)
{
    for (const auto& id : m_requests.keys())
        apply(lostAnswer(QStringLiteral("canvas.request"), id, message));
    for (const auto& id : { m_browserStatusRequest, m_browserStepRequest }) {
        if (!id.isEmpty())
            applyBrowser({ { QStringLiteral("type"), QStringLiteral("browser.error") }, { QStringLiteral("requestId"), id },
                { QStringLiteral("message"), message } });
    }
    for (const auto& id : m_screenRequests.keys())
        applyScreen({ { QStringLiteral("type"), QStringLiteral("screen.error") }, { QStringLiteral("requestId"), id },
            { QStringLiteral("message"), message } });
}

void CanvasModel::reset()
{
    m_desktops.clear();
    emit desktopChanged();
    m_marks.clear();
    m_firstSeen.clear();
    m_opened.clear();
    m_noticed.clear();
    m_shut.clear();
    m_sequences.clear();
    m_picks.clear();
    m_lastFiles.clear();
    m_closed.clear();
    m_opening.clear();
    m_chosen.clear();
    m_shelves.clear();
    m_woken.clear();
    m_screenRequests.clear();
    m_stored.clear();
    m_storedOrder.clear();
    m_readings.clear();
    m_requests.clear();
    m_published.clear();
    m_browserChecked.reset();
    m_browserStatusRequest.clear();
    m_browserStepRequest.clear();
    m_browserWork.clear();
    emit browserChanged();
    touch();
}
}
