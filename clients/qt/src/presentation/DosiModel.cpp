#include "presentation/DosiModel.hpp"
#include "presentation/AgentPictures.hpp"
#include "presentation/CanvasModel.hpp"
#include "presentation/DesktopStateModel.hpp"
#include "presentation/DosiWords.hpp"
#include "presentation/ProjectsModel.hpp"
#include "presentation/SessionActionsModel.hpp"
#include "presentation/SessionCatalogModel.hpp"
#include "presentation/Workspace.hpp"

#include <QJsonArray>
#include <QLocale>
#include <QCoreApplication>
#include <QBuffer>
#include <QClipboard>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QGuiApplication>
#include <QImageReader>
#include <QMimeData>
#include <QPointer>
#include <QThreadPool>
#include <kodosi_runtime.h>

#include <algorithm>
#include <utility>

namespace kodosi {
namespace {
QVariantMap bodyOf(const QVariant& item)
{
    return item.toMap().value(QStringLiteral("body")).toMap();
}

QString kindOf(const QVariant& item)
{
    return bodyOf(item).value(QStringLiteral("kind")).toString();
}

QString turnOf(const QVariant& item)
{
    return item.toMap().value(QStringLiteral("turn")).toString();
}

QString idOf(const QVariant& item)
{
    return item.toMap().value(QStringLiteral("id")).toString();
}

bool grows(const QVariantMap& known, const QVariantMap& next)
{
    auto had = bodyOf(known);
    auto has = bodyOf(next);
    const auto kind = has.value(QStringLiteral("kind")).toString();
    if ((kind != QStringLiteral("text") && kind != QStringLiteral("reasoning")) || !has.value(QStringLiteral("live")).toBool())
        return false;
    const auto before = had.take(QStringLiteral("text")).toString();
    if (before.isEmpty() || !has.take(QStringLiteral("text")).toString().startsWith(before))
        return false;
    auto rest = known;
    auto restNext = next;
    rest.insert(QStringLiteral("body"), had);
    restNext.insert(QStringLiteral("body"), has);
    return rest == restNext;
}

bool refers(const QString& reference, const QString& id, const QString& name)
{
    return !reference.isEmpty()
        && (id == reference || (reference.size() >= 4 && id.endsWith(reference))
            || name.compare(reference, Qt::CaseInsensitive) == 0);
}

QString referredId(const QVariantList& entries, const QString& reference)
{
    if (reference.isEmpty())
        return {};
    const auto find = [&](const auto& matches) {
        for (const auto& value : entries) {
            const auto entry = value.toMap();
            const auto id = entry.value(QStringLiteral("id")).toString();
            if (matches(id, entry.value(QStringLiteral("name")).toString()))
                return id;
        }
        return QString {};
    };
    const auto exact = find([&](const QString& id, const QString& name) { return id == reference || name == reference; });
    return exact.isEmpty() ? find([&](const QString& id, const QString& name) { return refers(reference, id, name); }) : exact;
}

bool openQuestion(const QVariantMap& content)
{
    return content.value(QStringLiteral("kind")).toString() == QStringLiteral("question")
        && content.value(QStringLiteral("answer")).isNull();
}

bool fileReceipt(const QVariant& item)
{
    const auto body = bodyOf(item);
    return kindOf(item) == QStringLiteral("tool") && body.value(QStringLiteral("action")) == QStringLiteral("show")
        && body.value(QStringLiteral("status")) == QStringLiteral("done")
        && body.value(QStringLiteral("target")).toMap().value(QStringLiteral("kind")) == QStringLiteral("file");
}

QJsonValue optional(const QString& value)
{
    return value.isEmpty() ? QJsonValue(QJsonValue::Null) : QJsonValue(value);
}
}

DosiModel::DosiModel(Workspace& workspace, SessionCatalogModel& sessions)
    : m_workspace(workspace)
    , m_sessions(sessions)
{
    connect(&sessions, &SessionCatalogModel::folderGroupsChanged, this, [this] {
        if (!m_items.isEmpty())
            rebuild(false);
    });
    connect(&workspace.m_projects, &ProjectsModel::catalogChanged, this, [this] {
        if (!m_items.isEmpty())
            rebuild(false);
    });
    connect(&workspace.m_desktop, &DesktopStateModel::dosiOpenChanged, this, &DosiModel::refreshSeen);
    connect(&workspace.m_desktop, &DesktopStateModel::sidebarOpenChanged, this, &DosiModel::refreshSeen);
    connect(&sessions, &SessionCatalogModel::dosiCanvasesChanged, this, &DosiModel::canvasChanged);
    connect(&sessions, &SessionCatalogModel::dosiCanvasesChanged, this, [this] {
        if (!m_items.isEmpty())
            rebuild(false);
    });
    connect(&workspace.m_desktop, &DesktopStateModel::dosiCanvasChanged, this, &DosiModel::canvasChanged);
}

QString DosiModel::state() const
{
    const auto value = m_snapshot.value(QStringLiteral("state")).toString();
    return value.isEmpty() ? QStringLiteral("unavailable") : value;
}

bool DosiModel::busy() const
{
    const auto value = state();
    return value == QStringLiteral("working") || value == QStringLiteral("stopping");
}

bool DosiModel::workingHere() const
{
    return m_snapshot.value(QStringLiteral("workingHere")).toBool();
}

QString DosiModel::mood() const
{
    const auto value = state();
    if (value == QStringLiteral("unavailable") || value == QStringLiteral("off"))
        return QStringLiteral("off");
    if (value == QStringLiteral("stopping"))
        return QStringLiteral("stopping");
    if (value != QStringLiteral("working")) {
        if (value == QStringLiteral("idle") && asking())
            return QStringLiteral("asking");
        if (value == QStringLiteral("idle") && !m_items.isEmpty() && kindOf(m_items.last()) == QStringLiteral("notice")
            && bodyOf(m_items.last()).value(QStringLiteral("tone")).toString() != QStringLiteral("stopped"))
            return QStringLiteral("stuck");
        return QStringLiteral("resting");
    }
    if (m_items.isEmpty())
        return QStringLiteral("thinking");
    const auto content = bodyOf(m_items.last());
    const auto last = content.value(QStringLiteral("kind")).toString();
    const auto live = content.value(QStringLiteral("live")).toBool();
    if (last == QStringLiteral("reasoning") && live)
        return QStringLiteral("thinking");
    if (last == QStringLiteral("text") && live)
        return QStringLiteral("talking");
    if (last == QStringLiteral("question"))
        return QStringLiteral("asking");
    if (last == QStringLiteral("tool") && content.value(QStringLiteral("status")).toString() == QStringLiteral("running")) {
        static const QStringList reads { QStringLiteral("look"), QStringLiteral("read"), QStringLiteral("wait"),
            QStringLiteral("search"), QStringLiteral("fetch") };
        return reads.contains(content.value(QStringLiteral("action")).toString()) ? QStringLiteral("reading")
                                                                                   : QStringLiteral("working");
    }
    return QStringLiteral("thinking");
}

QString DosiModel::line() const
{
    const auto value = state();
    if (value == QStringLiteral("unavailable"))
        return tr("Set up Dosi");
    if (value == QStringLiteral("stopping"))
        return tr("Dosi is stopping");
    if (value == QStringLiteral("working")) {
        const auto computer = m_snapshot.value(QStringLiteral("remote")).toObject().value(QStringLiteral("computer")).toString();
        return computer.isEmpty() ? tr("Dosi is working") : tr("Dosi is working on %1").arg(computer);
    }
    if (asking())
        return tr("Dosi has a question");
    return unseen() ? tr("Dosi answered") : tr("Ask Dosi");
}

bool DosiModel::unseen() const
{
    return !busy() && !m_items.isEmpty() && turnOf(m_items.last()) != m_seenTurn
        && kindOf(m_items.last()) != QStringLiteral("person");
}

bool DosiModel::asking() const
{
    return std::any_of(m_items.cbegin(), m_items.cend(), [](const QVariant& item) { return openQuestion(bodyOf(item)); });
}

QVariantList DosiModel::touched() const
{
    QVariantList result;
    if (!busy() || m_items.isEmpty())
        return result;
    const auto turn = turnOf(m_items.last());
    QStringList keys;
    for (auto item = m_items.crbegin(); item != m_items.crend() && result.size() < 3; ++item) {
        if (turnOf(*item) != turn || kindOf(*item) != QStringLiteral("tool"))
            continue;
        const auto target = bodyOf(*item).value(QStringLiteral("target")).toMap();
        const auto kind = target.value(QStringLiteral("kind")).toString();
        const auto value = target.value(QStringLiteral("value")).toString();
        const auto key = kind + QLatin1Char(':') + value;
        if ((kind != QStringLiteral("terminal") && kind != QStringLiteral("project")) || keys.contains(key))
            continue;
        const auto id = kind == QStringLiteral("terminal") ? terminalId(value) : projectId(value);
        if (id.isEmpty())
            continue;
        keys.append(key);
        result.prepend(QVariantMap { { QStringLiteral("kind"), kind }, { QStringLiteral("id"), id }, { QStringLiteral("key"), key } });
    }
    return result;
}

QString DosiModel::liveTurn() const
{
    return busy() && !m_items.isEmpty() ? turnOf(m_items.last()) : QString {};
}

bool DosiModel::pending() const
{
    if (state() != QStringLiteral("working") || !m_snapshot.value(QStringLiteral("remote")).toObject().isEmpty())
        return false;
    if (m_items.isEmpty())
        return true;
    const auto turn = turnOf(m_items.last());
    for (auto item = m_items.crbegin(); item != m_items.crend() && turnOf(*item) == turn; ++item) {
        const auto content = bodyOf(*item);
        if (content.value(QStringLiteral("live")).toBool() || openQuestion(content)
            || content.value(QStringLiteral("status")).toString() == QStringLiteral("running"))
            return false;
    }
    return true;
}

QVariantMap DosiModel::details() const
{
    QStringList agents;
    for (const auto& value : m_snapshot.value(QStringLiteral("agents")).toArray()) {
        const auto agent = value.toObject();
        if (agent.value(QStringLiteral("installed")).toBool())
            agents.append(agent.value(QStringLiteral("agent")).toString());
    }
    const auto shared = m_snapshot.value(QStringLiteral("shared")).toBool();
    const auto started = m_snapshot.value(QStringLiteral("conversation")).toObject().value(QStringLiteral("startedAt"));
    const auto place = shared ? tr("on all your computers") : tr("on this computer");
    const auto conversation = started.isDouble()
        ? tr("Started %1, %2").arg(QLocale().toString(QDateTime::fromMSecsSinceEpoch(started.toInteger()), QLocale::ShortFormat), place)
        : place;
    return {
        { QStringLiteral("remote"), m_snapshot.value(QStringLiteral("remote")).toObject().value(QStringLiteral("computer")).toString() },
        { QStringLiteral("earlier"), m_earlier },
        { QStringLiteral("loadingEarlier"), m_loadingEarlier },
        { QStringLiteral("queued"), m_snapshot.value(QStringLiteral("queued")).toArray().toVariantList() },
        { QStringLiteral("folder"), m_snapshot.value(QStringLiteral("folder")).toString() },
        { QStringLiteral("conversation"), conversation },
        { QStringLiteral("setup"), m_snapshot.value(QStringLiteral("setup")).toObject().toVariantMap() },
        { QStringLiteral("agents"), agents },
    };
}

void DosiModel::setDraft(const QString& draft)
{
    if (m_draft == draft)
        return;
    m_draft = draft;
    emit draftChanged();
}

QStringList DosiModel::attachmentNames() const
{
    QStringList names;
    for (const auto& file : m_files)
        names.append(file.ink.isEmpty() ? QFileInfo(file.path).fileName() : QStringLiteral("ink.png"));
    return names;
}

qint64 DosiModel::attachmentBytes() const
{
    qint64 bytes = 0;
    for (const auto& file : m_files)
        bytes += file.ink.isEmpty() ? QFileInfo(file.path).size() : file.ink.size();
    return bytes;
}

bool DosiModel::addInk(const QString& encoded)
{
    if (m_sendingFiles || m_files.size() >= KODOSI_MESSAGE_MAX_FILES)
        return false;
    const auto png = inkPicture(encoded);
    if (png.isEmpty() || attachmentBytes() + png.size() > KODOSI_MESSAGE_MAX_BYTES)
        return false;
    m_files.append({ .path = {}, .ink = png });
    emit draftChanged();
    return true;
}

void DosiModel::addFiles(const QList<QUrl>& files)
{
    if (m_sendingFiles)
        return;
    auto kept = m_files;
    auto bytes = attachmentBytes();
    for (const auto& url : files) {
        const QFileInfo file(url.toLocalFile());
        if (!url.isLocalFile() || !file.isFile() || !file.isReadable()) {
            m_workspace.setError(unreadableFile());
            return;
        }
        const auto path = QDir::toNativeSeparators(file.absoluteFilePath());
        if (std::ranges::any_of(kept, [&path](const DraftFile& entry) { return entry.path == path; }))
            continue;
        if (kept.size() >= KODOSI_MESSAGE_MAX_FILES || file.size() > KODOSI_MESSAGE_MAX_BYTES - bytes) {
            m_workspace.setError(QCoreApplication::translate("kodosi::SessionChat", "A message takes up to %1 files, %2 MB in all.")
                    .arg(KODOSI_MESSAGE_MAX_FILES).arg(KODOSI_MESSAGE_MAX_BYTES >> 20));
            return;
        }
        kept.append({ .path = path, .ink = {} });
        bytes += file.size();
    }
    m_files = kept;
    emit draftChanged();
}

void DosiModel::removeFile(int index)
{
    if (!m_sendingFiles && index >= 0 && index < m_files.size()) {
        m_files.removeAt(index);
        emit draftChanged();
    }
}

bool DosiModel::pasteFiles()
{
    const auto* mime = QGuiApplication::clipboard()->mimeData();
    if (!mime || !mime->hasUrls())
        return false;
    const auto urls = mime->urls();
    if (urls.isEmpty() || !std::ranges::all_of(urls, &QUrl::isLocalFile))
        return false;
    addFiles(urls);
    return true;
}

void DosiModel::endFileSend()
{
    removePictureFiles(std::exchange(m_preparedPictures, {}));
    m_fileRequest.clear();
    m_sendingFiles = false;
    emit draftChanged();
}

void DosiModel::sendFiles(const QString& message, QJsonObject values)
{
    m_sendingFiles = true;
    emit draftChanged();
    QThreadPool::globalInstance()->start([owner = QPointer(this), attached = m_files, generation = m_fileGeneration,
                                             message, values = std::move(values)]() mutable {
        QStringList pictures, files;
        QString error;
        for (const auto& item : attached) {
            if (item.ink.isEmpty() && QImageReader::imageFormat(item.path).isEmpty()) {
                files.append(item.path);
                continue;
            }
            QFile file(item.path);
            QBuffer ink;
            ink.setData(item.ink);
            QIODevice& source = item.ink.isEmpty() ? static_cast<QIODevice&>(file) : ink;
            const auto temp = agentPictureFile();
            if (!source.open(QIODevice::ReadOnly) || !readyPicture(source, temp)) {
                QFile::remove(temp);
                error = unreadablePicture();
                break;
            }
            pictures.append(temp);
        }
        QMetaObject::invokeMethod(QCoreApplication::instance(), [owner, generation, message, error, pictures, files,
                                                                   values = std::move(values)]() mutable {
            if (!owner || owner->m_fileGeneration != generation) {
                removePictureFiles(pictures);
                return;
            }
            owner->m_preparedPictures = pictures;
            if (error.isEmpty()) {
                values.insert(QStringLiteral("pictures"), QJsonArray::fromStringList(pictures));
                values.insert(QStringLiteral("files"), QJsonArray::fromStringList(files));
                const auto type = QStringLiteral("dosi.send");
                owner->m_fileRequest = owner->m_workspace.sendRequest(type, std::move(values));
                if (!owner->m_fileRequest.isEmpty()) {
                    owner->m_pending.insert(owner->m_fileRequest, { type, message });
                    return;
                }
            } else {
                owner->m_workspace.setError(error);
            }
            owner->endFileSend();
        });
    });
}

QVariantMap DosiModel::canvas() const
{
    const auto canvases = m_sessions.dosiCanvases();
    const auto picked = m_workspace.m_desktop.dosiCanvasComputer();
    const auto wanted = picked.isEmpty()
        ? m_snapshot.value(QStringLiteral("last")).toObject().value(QStringLiteral("device")).toString() : picked;
    for (const auto& canvas : canvases) {
        if (const auto fields = canvas.toMap(); fields.value(QStringLiteral("computerId")).toString() == wanted)
            return fields;
    }
    return canvases.isEmpty() ? QVariantMap {} : canvases.first().toMap();
}

void DosiModel::ask(const QString& words)
{
    const auto written = m_draft.trimmed();
    setDraft(written.isEmpty() ? words : written + QLatin1Char('\n') + words);
    m_workspace.m_desktop.openDosi();
    emit asked();
}

QJsonObject DosiModel::context() const
{
    const auto& desktop = m_workspace.m_desktop;
    QString terminal;
    QString project;
    if (desktop.activeView() == DesktopStateModel::Sessions) {
        terminal = desktop.selectedSessionId();
    } else if (desktop.activeView() == DesktopStateModel::Projects) {
        project = m_workspace.m_projects.selectedProjectId();
        if (!project.isEmpty())
            terminal = m_workspace.m_projects.presentation().value(QStringLiteral("terminal")).toString();
    }
    if (terminal.isEmpty() && project.isEmpty())
        return {};
    return { { QStringLiteral("terminal"), optional(terminal) }, { QStringLiteral("project"), optional(project) } };
}

void DosiModel::send(const QString& text)
{
    const bool typed = text.isEmpty();
    const auto message = (typed ? m_draft : text).trimmed();
    if ((message.isEmpty() && (!typed || m_files.isEmpty())) || (typed && m_sendingFiles) || state() == QStringLiteral("unavailable"))
        return;
    QJsonObject values { { QStringLiteral("text"), message } };
    if (const auto where = context(); !where.isEmpty())
        values.insert(QStringLiteral("context"), where);
    if (typed && !m_files.isEmpty()) {
        sendFiles(message, std::move(values));
        return;
    }
    if (typed)
        setDraft({});
    request(QStringLiteral("dosi.send"), values, typed ? std::optional(message) : std::nullopt);
}

void DosiModel::stop()
{
    request(QStringLiteral("dosi.stop"));
}

void DosiModel::unqueue(const QString& id)
{
    request(QStringLiteral("dosi.unqueue"), { { QStringLiteral("queuedId"), id } });
}

void DosiModel::use(bool on)
{
    m_workspace.m_desktop.setDosiOn(on);
    request(QStringLiteral("dosi.use"), { { QStringLiteral("on"), on } });
}

void DosiModel::answer(const QString& itemId, const QStringList& choices)
{
    request(QStringLiteral("dosi.answer"),
        { { QStringLiteral("itemId"), itemId }, { QStringLiteral("choices"), QJsonArray::fromStringList(choices) } });
}

void DosiModel::renew()
{
    request(QStringLiteral("dosi.new"));
}

void DosiModel::choose(const QVariantMap& change)
{
    QJsonObject value { { QStringLiteral("type"), change.value(QStringLiteral("type")).toString() } };
    const QStringList keys = value.value(QStringLiteral("type")).toString() == QStringLiteral("pick")
        ? QStringList { QStringLiteral("agent"), QStringLiteral("account"), QStringLiteral("model"), QStringLiteral("effort") }
        : QStringList { QStringLiteral("agent") };
    for (const auto& key : keys)
        value.insert(key, optional(change.value(key).toString()));
    request(QStringLiteral("dosi.setup"), { { QStringLiteral("change"), value } }, QString {});
}

void DosiModel::loadInstructions()
{
    request(QStringLiteral("dosi.instructions.read"), {}, QString {});
}

void DosiModel::saveInstructions(const QString& text)
{
    m_instructions.insert(QStringLiteral("saving"), true);
    emit instructionsChanged();
    request(QStringLiteral("dosi.instructions.write"), { { QStringLiteral("text"), text } }, QString {});
}

void DosiModel::resetInstructions()
{
    m_instructions.insert(QStringLiteral("saving"), true);
    emit instructionsChanged();
    request(QStringLiteral("dosi.instructions.write"), { { QStringLiteral("text"), QJsonValue(QJsonValue::Null) } }, QString {});
}

void DosiModel::loadMemory()
{
    request(QStringLiteral("dosi.memory.read"), {}, QString {});
}

void DosiModel::saveMemory(const QString& text)
{
    m_memory.insert(QStringLiteral("saving"), true);
    emit memoryChanged();
    request(QStringLiteral("dosi.memory.write"), { { QStringLiteral("text"), text } }, QString {});
}

void DosiModel::resetMemory()
{
    m_memory.insert(QStringLiteral("saving"), true);
    emit memoryChanged();
    request(QStringLiteral("dosi.memory.write"), { { QStringLiteral("text"), QJsonValue(QJsonValue::Null) } }, QString {});
}

int DosiModel::memoryLineCount(const QString& text)
{
    auto end = text.size();
    while (end > 0 && (text[end - 1] == u'\n' || text[end - 1] == u'\r'))
        --end;
    if (end == 0)
        return 0;
    const auto trimmed = QStringView(text).left(end);
    int lines = 1;
    for (qsizetype i = 0; i < trimmed.size(); ++i) {
        if (trimmed[i] == u'\n')
            ++lines;
        else if (trimmed[i] == u'\r' && (i + 1 >= trimmed.size() || trimmed[i + 1] != u'\n'))
            ++lines;
    }
    return lines;
}

int DosiModel::memoryByteCount(const QString& text)
{
    return static_cast<int>(text.toUtf8().size());
}

void DosiModel::loadEarlier()
{
    if (!m_earlier || m_loadingEarlier || m_items.isEmpty())
        return;
    m_loadingEarlier = true;
    emit changed();
    const auto first = idOf(m_items.first());
    request(QStringLiteral("dosi.history"), { { QStringLiteral("before"), first } }, first);
}

void DosiModel::open(const QString& place, const QString& value)
{
    auto& desktop = m_workspace.m_desktop;
    if (place == QStringLiteral("terminal")) {
        if (const auto id = terminalId(value); !id.isEmpty())
            m_workspace.m_sessionActions.activate(id);
    } else if (place == QStringLiteral("project")) {
        if (const auto id = projectId(value); !id.isEmpty()) {
            desktop.setActiveView(DesktopStateModel::Projects);
            m_workspace.m_projects.open(id);
        }
    } else if (place == QStringLiteral("terminals")) {
        desktop.setActiveView(DesktopStateModel::Sessions);
    }
}

QVariantMap DosiModel::confirmedCanvas(const QVariantMap& item) const
{
    if (!fileReceipt(item))
        return {};
    const auto computer = item.value(QStringLiteral("computer")).toString();
    QVariantMap chosen;
    for (const auto& entry : m_sessions.dosiCanvases()) {
        const auto canvas = entry.toMap();
        const bool here = canvas.value(QStringLiteral("kind")).toString() == QStringLiteral("local");
        if (!canvas.value(QStringLiteral("isOwner")).toBool() || !canvas.value(QStringLiteral("dosi")).toBool()
            || (computer.isEmpty() ? !here : here || canvas.value(QStringLiteral("hostLabel")).toString() != computer))
            continue;
        if (!chosen.isEmpty())
            return {};
        chosen = canvas;
    }
    if (chosen.isEmpty())
        return {};
    const auto canvas = chosen.value(QStringLiteral("canvas")).toMap();
    const auto workingDir = chosen.value(QStringLiteral("displayDirectory")).toString();
    const auto target = bodyOf(item).value(QStringLiteral("target")).toMap();
    const auto value = target.value(QStringLiteral("value")).toString();
    if (value.isEmpty())
        return {};
    QVariantMap match;
    int names = 0;
    const bool hasSlash = value.contains(u'/') || value.contains(u'\\');
    QString relativeFull;
    if (hasSlash && !workingDir.isEmpty()) {
        auto cleaned = value;
        if (cleaned.startsWith(QStringLiteral("./")) || cleaned.startsWith(QStringLiteral(".\\")))
            cleaned = cleaned.mid(2);
        const auto parts = cleaned.split(u'/') + cleaned.split(u'\\');
        if (!cleaned.startsWith(u'/') && !cleaned.startsWith(u'\\') && !parts.contains(QStringLiteral(".."))) {
            auto dir = workingDir;
            while (dir.endsWith(u'/') || dir.endsWith(u'\\'))
                dir.chop(1);
            const QChar sep = dir.contains(u'\\') && !dir.contains(u'/') ? u'\\' : u'/';
            cleaned.replace(sep == u'/' ? u'\\' : u'/', sep);
            relativeFull = dir + sep + cleaned;
        }
    }
    for (const auto& entry : canvas.value(QStringLiteral("items")).toList()) {
        const auto file = entry.toMap();
        const auto key = file.value(QStringLiteral("key")).toString();
        if (key == value || (!relativeFull.isEmpty() && key == relativeFull)) {
            match = file;
            names = 1;
            break;
        }
        if (!hasSlash && (file.value(QStringLiteral("name")).toString() == value || SessionCatalogModel::folderName(key) == value)) {
            ++names;
            match = file;
        }
    }
    const auto key = match.value(QStringLiteral("key")).toString();
    if (names != 1 || match.value(QStringLiteral("missing")).toBool() || key.isEmpty()
        || key == QStringLiteral("screen") || key == QStringLiteral("browser"))
        return {};
    return { { QStringLiteral("canvasId"), chosen.value(QStringLiteral("id")) },
        { QStringLiteral("computerId"), chosen.value(QStringLiteral("computerId")) }, { QStringLiteral("key"), key },
        { QStringLiteral("name"), match.value(QStringLiteral("name")) } };
}

void DosiModel::show(const QString& itemId, const QString& sessionId, const QString& key)
{
    const auto found = std::ranges::find(m_items, itemId, idOf);
    if (found == m_items.end() || sessionId.isEmpty() || key.isEmpty() || !m_workspace.m_canvas)
        return;
    const auto chosen = confirmedCanvas(found->toMap());
    if (chosen.value(QStringLiteral("canvasId")).toString() != sessionId || chosen.value(QStringLiteral("key")).toString() != key)
        return;
    auto& desktop = m_workspace.m_desktop;
    desktop.setDosiCanvasComputer(chosen.value(QStringLiteral("computerId")).toString());
    m_workspace.m_canvas->reveal(sessionId, key);
    desktop.openDosi();
    desktop.setDosiCanvasShown(true);
}

void DosiModel::showSection(const QString& place, const QString& value, const QString& computer)
{
    if (place != QStringLiteral("url") && place != QStringLiteral("tool"))
        return;
    const auto section = place == QStringLiteral("url") || value == QStringLiteral("browser")
        ? QStringLiteral("browser") : QStringLiteral("screen");
    QVariantMap chosen;
    bool found = false;
    for (const auto& entry : m_sessions.dosiCanvases()) {
        const auto canvas = entry.toMap();
        const auto here = canvas.value(QStringLiteral("kind")).toString() == QStringLiteral("local");
        if (computer.isEmpty() ? !here : here || canvas.value(QStringLiteral("hostLabel")).toString() != computer)
            continue;
        found = canvas.value(QStringLiteral("canvas")).toMap().contains(section);
        if (chosen.isEmpty() || found)
            chosen = canvas;
        if (found)
            break;
    }
    if (chosen.isEmpty())
        return;
    auto& desktop = m_workspace.m_desktop;
    desktop.setDosiCanvasComputer(chosen.value(QStringLiteral("computerId")).toString());
    if (found && m_workspace.m_canvas)
        m_workspace.m_canvas->reveal(chosen.value(QStringLiteral("id")).toString(), section);
    desktop.openDosi();
    desktop.setDosiCanvasShown(true);
}

QString DosiModel::terminalId(const QString& reference) const
{
    return referredId(m_sessions.sessions(), reference);
}

QString DosiModel::projectId(const QString& reference) const
{
    return referredId(m_workspace.m_projects.projects(), reference);
}

QString DosiModel::moodLabel(const QString& name)
{
    return DosiWords::mood(name);
}

void DosiModel::apply(const QString& type, const QJsonObject& event)
{
    if (type == QStringLiteral("dosi.snapshot"))
        applySnapshot(event.value(QStringLiteral("dosi")).toObject());
    else if (type == QStringLiteral("dosi.item"))
        upsert(event.value(QStringLiteral("item")).toObject().toVariantMap());
    else if (type == QStringLiteral("dosi.result"))
        receiveResult(event);
    else if (type == QStringLiteral("dosi.error"))
        receiveError(event);
}

void DosiModel::applySnapshot(const QJsonObject& dosi)
{
    const auto conversation = [](const QJsonObject& snapshot) {
        return snapshot.value(QStringLiteral("conversation")).toObject().value(QStringLiteral("id")).toString();
    };
    const bool replaced = m_snapshot.isEmpty() || conversation(m_snapshot) != conversation(dosi);
    const bool moved = m_snapshot.value(QStringLiteral("last")) != dosi.value(QStringLiteral("last"));
    if (replaced && !m_snapshot.isEmpty() && m_sendingFiles && m_fileRequest.isEmpty()) {
        ++m_fileGeneration;
        endFileSend();
    }
    m_snapshot = dosi;
    if (moved)
        emit canvasChanged();
    m_workspace.m_desktop.setDosiOn(state() != QStringLiteral("off"));
    const auto items = dosi.value(QStringLiteral("items")).toArray().toVariantList();
    qsizetype start = -1;
    if (!replaced && dosi.value(QStringLiteral("earlier")).toBool() && !items.isEmpty()) {
        const auto first = idOf(items.first());
        for (qsizetype index = 0; index < m_items.size(); ++index) {
            if (idOf(m_items.at(index)) == first) {
                start = index;
                break;
            }
        }
    }
    if (start < 0) {
        m_items = items;
        m_earlier = dosi.value(QStringLiteral("earlier")).toBool();
    } else {
        m_items = m_items.mid(0, start) + items;
    }
    if (!m_primed && !conversation(dosi).isEmpty()) {
        m_primed = true;
        if (!busy() && !m_items.isEmpty())
            m_seenTurn = turnOf(m_items.last());
    }
    rebuild();
}

void DosiModel::upsert(const QVariantMap& item)
{
    const auto id = idOf(item);
    const auto found = std::find_if(m_items.rbegin(), m_items.rend(), [&](const QVariant& entry) { return idOf(entry) == id; });
    if (found == m_items.rend()) {
        m_items.append(item);
    } else {
        const bool grew = grows(found->toMap(), item);
        *found = item;
        if (grew && grow(item))
            return;
    }
    touch(item);
    rebuild();
}

bool DosiModel::grow(const QVariantMap& item)
{
    const auto id = idOf(item);
    const auto found = std::find_if(m_rows.rbegin(), m_rows.rend(), [&](const QVariant& row) { return idOf(row) == id; });
    if (found == m_rows.rend())
        return false;
    auto row = found->toMap();
    const auto kind = row.value(QStringLiteral("kind")).toString();
    if (kind != kindOf(item))
        return false;
    const auto words = bodyOf(item).value(QStringLiteral("text")).toString();
    row.insert(QStringLiteral("text"), words);
    *found = row;
    m_thread.setValue(m_rows.rend() - found - 1, row);
    if (const auto shown = m_prose.find(id); shown != m_prose.end())
        shown->rows->setValuesFrom(shown->reading.read(words), shown->reading.blocks());
    return true;
}

void DosiModel::showRows()
{
    QSet<QString> kept;
    for (const auto& value : std::as_const(m_rows)) {
        const auto row = value.toMap();
        if (row.value(QStringLiteral("kind")).toString() != QStringLiteral("text"))
            continue;
        const auto id = idOf(row);
        kept.insert(id);
        auto& shown = m_prose[id];
        if (!shown.rows) {
            shown.rows = new KeyedListModel(this);
            shown.rows->setKey(QStringLiteral("key"));
        }
        shown.rows->setValuesFrom(shown.reading.read(row.value(QStringLiteral("text")).toString()), shown.reading.blocks());
    }
    m_prose.removeIf([&kept](const auto& entry) {
        if (kept.contains(entry.key()))
            return false;
        entry.value().rows->deleteLater();
        return true;
    });
    m_thread.setValues(m_rows);
}

KeyedListModel* DosiModel::prose(const QString& id) const
{
    const auto shown = m_prose.constFind(id);
    return shown == m_prose.cend() ? nullptr : shown->rows;
}

void DosiModel::touch(const QVariantMap& item)
{
    const auto content = bodyOf(item);
    const auto target = content.value(QStringLiteral("target")).toMap();
    if (content.value(QStringLiteral("kind")).toString() != QStringLiteral("tool")
        || target.value(QStringLiteral("kind")).toString() != QStringLiteral("terminal"))
        return;
    const auto session = terminalId(target.value(QStringLiteral("value")).toString());
    if (session.isEmpty())
        return;
    const auto id = idOf(item);
    auto current = m_touches.value(session).toMap();
    if (!m_touched.contains(id)) {
        if (m_touched.size() >= 512)
            m_touched.clear();
        m_touched.insert(id);
        current = { { QStringLiteral("count"), current.value(QStringLiteral("count")).toInt() + 1 }, { QStringLiteral("item"), id } };
    } else if (current.value(QStringLiteral("item")).toString() != id) {
        return;
    }
    static const QStringList shown { QStringLiteral("type"), QStringLiteral("press"), QStringLiteral("interrupt") };
    current.insert(QStringLiteral("said"), DosiWords::said(content));
    current.insert(QStringLiteral("running"), content.value(QStringLiteral("status")).toString() == QStringLiteral("running"));
    current.insert(QStringLiteral("shows"), shown.contains(content.value(QStringLiteral("action")).toString()));
    m_touches.insert(session, current);
    emit touchesChanged();
}

void DosiModel::receiveResult(const QJsonObject& event)
{
    const auto found = m_pending.constFind(event.value(QStringLiteral("requestId")).toString());
    if (found == m_pending.cend())
        return;
    const auto pending = found.value();
    m_pending.erase(found);
    if (!m_fileRequest.isEmpty() && event.value(QStringLiteral("requestId")).toString() == m_fileRequest) {
        if (m_draft.trimmed() == pending.value)
            setDraft({});
        m_files.clear();
        endFileSend();
        return;
    }
    if (pending.operation.startsWith(QStringLiteral("dosi.instructions"))) {
        const auto saved = event.value(QStringLiteral("instructions")).toObject();
        m_instructions = { { QStringLiteral("text"), saved.value(QStringLiteral("text")).toString() },
            { QStringLiteral("edited"), saved.value(QStringLiteral("edited")).toBool() },
            { QStringLiteral("loaded"), true }, { QStringLiteral("saving"), false }, { QStringLiteral("failed"), false },
            { QStringLiteral("message"), QString {} } };
        emit instructionsChanged();
        return;
    }
    if (pending.operation.startsWith(QStringLiteral("dosi.memory"))) {
        const auto saved = event.value(QStringLiteral("memory")).toObject();
        m_memory = { { QStringLiteral("text"), saved.value(QStringLiteral("text")).toString() },
            { QStringLiteral("edited"), saved.value(QStringLiteral("edited")).toBool() },
            { QStringLiteral("loaded"), true }, { QStringLiteral("saving"), false }, { QStringLiteral("failed"), false },
            { QStringLiteral("message"), QString {} } };
        emit memoryChanged();
        return;
    }
    if (pending.operation == QStringLiteral("dosi.setup")) {
        emit saved();
        return;
    }
    if (pending.operation != QStringLiteral("dosi.history"))
        return;
    m_loadingEarlier = false;
    const auto page = event.value(QStringLiteral("page")).toObject();
    if (!m_items.isEmpty() && idOf(m_items.first()) == pending.value) {
        QSet<QString> known;
        for (const auto& item : std::as_const(m_items))
            known.insert(idOf(item));
        QVariantList earlier;
        for (const auto& value : page.value(QStringLiteral("items")).toArray()) {
            const auto item = value.toObject().toVariantMap();
            if (!known.contains(idOf(item)))
                earlier.append(item);
        }
        m_items = earlier + m_items;
        m_earlier = page.value(QStringLiteral("earlier")).toBool();
    }
    rebuild();
}

void DosiModel::receiveError(const QJsonObject& event)
{
    const auto message = event.value(QStringLiteral("message")).toString();
    const auto pending = m_pending.take(event.value(QStringLiteral("requestId")).toString());
    if (!m_fileRequest.isEmpty() && event.value(QStringLiteral("requestId")).toString() == m_fileRequest) {
        endFileSend();
        m_workspace.setError(message);
        return;
    }
    if (pending.operation.startsWith(QStringLiteral("dosi.instructions"))) {
        m_instructions.insert(QStringLiteral("saving"), false);
        m_instructions.insert(QStringLiteral("failed"), true);
        m_instructions.insert(QStringLiteral("message"), message);
        emit instructionsChanged();
        return;
    }
    if (pending.operation.startsWith(QStringLiteral("dosi.memory"))) {
        m_memory.insert(QStringLiteral("saving"), false);
        m_memory.insert(QStringLiteral("failed"), true);
        m_memory.insert(QStringLiteral("message"), message);
        emit memoryChanged();
        return;
    }
    if (pending.operation == QStringLiteral("dosi.history")) {
        m_loadingEarlier = false;
        emit changed();
    }
    if (pending.operation == QStringLiteral("dosi.send") && m_draft.isEmpty())
        setDraft(pending.value);
    if (event.value(QStringLiteral("refused")).toBool())
        return;
    m_workspace.setError(message);
}

void DosiModel::request(const QString& type, QJsonObject values, std::optional<QString> tracked)
{
    const auto id = m_workspace.sendRequest(type, std::move(values));
    if (id.isEmpty()) {
        if (type == QStringLiteral("dosi.send") && tracked && m_draft.isEmpty())
            setDraft(*tracked);
        if (type.startsWith(QStringLiteral("dosi.instructions")) && m_instructions.value(QStringLiteral("saving")).toBool()) {
            m_instructions.insert(QStringLiteral("saving"), false);
            m_instructions.insert(QStringLiteral("failed"), true);
            emit instructionsChanged();
        }
        if (type.startsWith(QStringLiteral("dosi.memory")) && m_memory.value(QStringLiteral("saving")).toBool()) {
            m_memory.insert(QStringLiteral("saving"), false);
            m_memory.insert(QStringLiteral("failed"), true);
            emit memoryChanged();
        }
        return;
    }
    if (tracked)
        m_pending.insert(id, { type, *tracked });
}

QVariantMap DosiModel::present(const QVariantMap& item) const
{
    const auto tool = bodyOf(item);
    const auto target = tool.value(QStringLiteral("target")).toMap();
    const auto targetKind = target.value(QStringLiteral("kind")).toString();
    const auto targetValue = target.value(QStringLiteral("value")).toString();
    const auto action = tool.value(QStringLiteral("action")).toString();
    const auto progress = tool.value(QStringLiteral("status")).toString();
    static const QStringList openable { QStringLiteral("terminal"), QStringLiteral("project"),
        QStringLiteral("terminals"), QStringLiteral("url") };
    static const QStringList onCanvas { QStringLiteral("file"), QStringLiteral("url"), QStringLiteral("tool") };
    const bool shows = action == QStringLiteral("show") && onCanvas.contains(targetKind);
    QVariantMap shown { { QStringLiteral("item"), idOf(item) }, { QStringLiteral("action"), action },
        { QStringLiteral("status"), progress }, { QStringLiteral("running"), progress == QStringLiteral("running") },
        { QStringLiteral("text"), tool.value(QStringLiteral("text")).toString() },
        { QStringLiteral("output"), tool.value(QStringLiteral("output")).toString() },
        { QStringLiteral("hasOutput"), !tool.value(QStringLiteral("output")).isNull() },
        { QStringLiteral("targetKind"), targetKind }, { QStringLiteral("targetValue"), targetValue },
        { QStringLiteral("receipt"), DosiWords::receipt(tool) }, { QStringLiteral("icon"), DosiWords::deed(action).icon },
        { QStringLiteral("openable"), shows ? targetKind != QStringLiteral("file") : openable.contains(targetKind) }, { QStringLiteral("onCanvas"), shows } };
    if (targetKind == QStringLiteral("terminal"))
        shown.insert(QStringLiteral("sessionId"), terminalId(targetValue));
    if (targetKind == QStringLiteral("project"))
        shown.insert(QStringLiteral("projectId"), projectId(targetValue));
    return shown;
}

QVariantMap DosiModel::row(const QVariantMap& item, bool starts) const
{
    const auto id = idOf(item);
    const auto content = bodyOf(item);
    const auto type = content.value(QStringLiteral("kind")).toString();
    QVariantMap shown { { QStringLiteral("id"), id }, { QStringLiteral("turn"), turnOf(item) },
        { QStringLiteral("starts"), starts }, { QStringLiteral("kind"), type },
        { QStringLiteral("computer"), item.value(QStringLiteral("computer")).toString() } };
    if (fileReceipt(item)) {
        const auto matched = confirmedCanvas(item);
        if (!matched.isEmpty()) {
            shown.insert(matched);
            shown.insert(QStringLiteral("kind"), QStringLiteral("canvasFile"));
            const auto output = content.value(QStringLiteral("output")).toString();
            if (!output.isEmpty())
                shown.insert(QStringLiteral("outputs"), QStringList { output });
            return shown;
        }
    }
    if (type == QStringLiteral("question")) {
        const auto reference = content.value(QStringLiteral("terminal")).toString();
        shown.insert(QStringLiteral("question"), content.value(QStringLiteral("question")).toString());
        shown.insert(QStringLiteral("options"), content.value(QStringLiteral("options")).toStringList());
        shown.insert(QStringLiteral("multiple"), content.value(QStringLiteral("multiple")).toBool());
        shown.insert(QStringLiteral("sessionId"), terminalId(reference));
        return shown;
    }
    shown.insert(QStringLiteral("text"), content.value(QStringLiteral("text")).toString());
    shown.insert(QStringLiteral("live"), content.value(QStringLiteral("live")).toBool());
    if (type == QStringLiteral("person")) {
        QStringList files;
        for (const auto& file : content.value(QStringLiteral("attachments")).toList())
            files.append(file.toMap().value(QStringLiteral("name")).toString());
        shown.insert(QStringLiteral("files"), files);
        for (const auto& ask : m_snapshot.value(QStringLiteral("asks")).toArray()) {
            const auto waiting = ask.toObject();
            if (waiting.value(QStringLiteral("item")).toString() == id) {
                shown.insert(QStringLiteral("waiting"),
                    waiting.value(QStringLiteral("computer")).toObject().value(QStringLiteral("name")).toString());
                shown.insert(QStringLiteral("cancellation"), waiting.value(QStringLiteral("cancellation")).toString());
            }
        }
    }
    if (type == QStringLiteral("reasoning"))
        shown.insert(QStringLiteral("seconds"),
            content.value(QStringLiteral("seconds")).isNull() ? -1 : content.value(QStringLiteral("seconds")).toInt());
    if (type == QStringLiteral("notice"))
        shown.insert(QStringLiteral("tone"), content.value(QStringLiteral("tone")).toString());
    return shown;
}

QVariantMap DosiModel::workRow(const QVariantList& trail, bool starts) const
{
    const auto first = trail.first().toMap();
    QVariantList steps;
    QVariantList bodies;
    QVariantList marks;
    QVariantList touched;
    QStringList thoughts;
    QVariantList decisions;
    QVariantList changedFiles;
    QStringList seenMarks;
    QStringList seenTouched;
    bool active = false;
    int failedCount = 0;
    int stepCount = 0;
    int reportedSeconds = 0;

    for (const auto& entry : trail) {
        const auto item = entry.toMap();
        const auto id = idOf(item);
        const auto content = bodyOf(item);
        const auto kind = content.value(QStringLiteral("kind")).toString();
        if (kind == QStringLiteral("reasoning")) {
            const auto words = content.value(QStringLiteral("text")).toString();
            if (!words.isEmpty())
                thoughts.append(words);
            if (!content.value(QStringLiteral("seconds")).isNull())
                reportedSeconds += content.value(QStringLiteral("seconds")).toInt();
        } else if (kind == QStringLiteral("tool")) {
            auto presented = present(item);
            presented.insert(QStringLiteral("itemKind"), QStringLiteral("tool"));
            presented.insert(QStringLiteral("id"), id);
            bodies.append(content);
            steps.append(presented);
            ++stepCount;
            active = active || presented.value(QStringLiteral("running")).toBool();
            if (presented.value(QStringLiteral("status")).toString() == QStringLiteral("failed"))
                ++failedCount;
            const auto action = presented.value(QStringLiteral("action")).toString();
            const auto targetKind = presented.value(QStringLiteral("targetKind")).toString();
            const auto targetValue = presented.value(QStringLiteral("targetValue")).toString();
            if ((action == QStringLiteral("edit") || action == QStringLiteral("write"))
                && targetKind == QStringLiteral("file")) {
                changedFiles.append(QVariantMap { { QStringLiteral("id"), id }, { QStringLiteral("path"), targetValue },
                    { QStringLiteral("action"), action } });
            }
            const auto markKey = targetKind + QLatin1Char('\n') + targetValue;
            static const QStringList sigilKinds { QStringLiteral("terminal"), QStringLiteral("terminals"),
                QStringLiteral("project"), QStringLiteral("projects"), QStringLiteral("agent") };
            if (sigilKinds.contains(targetKind) && !seenMarks.contains(markKey)) {
                seenMarks.append(markKey);
                marks.append(presented);
            }
            if ((targetKind == QStringLiteral("terminal") || targetKind == QStringLiteral("project"))
                && !targetValue.isEmpty() && !seenTouched.contains(markKey) && touched.size() < 3) {
                seenTouched.append(markKey);
                QString label = targetValue;
                const auto sId = presented.value(QStringLiteral("sessionId")).toString();
                const auto pId = presented.value(QStringLiteral("projectId")).toString();
                if (targetKind == QStringLiteral("terminal") && !sId.isEmpty()) {
                    const auto n = m_sessions.presentationForSession(sId).value(QStringLiteral("name")).toString();
                    if (!n.isEmpty())
                        label = n;
                } else if (targetKind == QStringLiteral("project") && !pId.isEmpty()) {
                    for (const auto& proj : m_workspace.m_projects.projects()) {
                        const auto pm = proj.toMap();
                        if (pm.value(QStringLiteral("id")).toString() == pId) {
                            const auto n = pm.value(QStringLiteral("name")).toString();
                            if (!n.isEmpty())
                                label = n;
                            break;
                        }
                    }
                }
                touched.append(QVariantMap { { QStringLiteral("kind"), targetKind }, { QStringLiteral("value"), targetValue },
                    { QStringLiteral("label"), label }, { QStringLiteral("sessionId"), sId },
                    { QStringLiteral("projectId"), pId }, { QStringLiteral("tool"), presented } });
            }
        } else if (kind == QStringLiteral("text")) {
            const auto words = content.value(QStringLiteral("text")).toString();
            if (!words.isEmpty()) {
                steps.append(QVariantMap { { QStringLiteral("itemKind"), QStringLiteral("text") },
                    { QStringLiteral("id"), id }, { QStringLiteral("text"), words } });
            }
        } else if (kind == QStringLiteral("question")) {
            const auto chosen = content.value(QStringLiteral("answer")).toStringList();
            const bool skipped = chosen.isEmpty();
            const auto answerLine = skipped ? tr("not answered") : chosen.join(QStringLiteral(", "));
            const auto qText = content.value(QStringLiteral("question")).toString();
            QVariantMap d { { QStringLiteral("itemKind"), QStringLiteral("question") }, { QStringLiteral("id"), id },
                { QStringLiteral("question"), qText }, { QStringLiteral("answered"), answerLine },
                { QStringLiteral("skipped"), skipped } };
            decisions.append(d);
            steps.append(d);
        }
    }

    bool hasTerminalMark = false;
    bool hasProjectMark = false;
    for (const auto& entry : marks) {
        const auto k = entry.toMap().value(QStringLiteral("targetKind")).toString();
        hasTerminalMark = hasTerminalMark || k == QStringLiteral("terminal");
        hasProjectMark = hasProjectMark || k == QStringLiteral("project");
    }
    QVariantList filteredMarks;
    for (const auto& entry : marks) {
        const auto k = entry.toMap().value(QStringLiteral("targetKind")).toString();
        if ((k == QStringLiteral("terminals") && hasTerminalMark) || (k == QStringLiteral("projects") && hasProjectMark))
            continue;
        filteredMarks.append(entry);
        if (filteredMarks.size() >= 4)
            break;
    }
    marks = filteredMarks;

    int seconds = reportedSeconds;
    if (seconds <= 0 && trail.size() >= 2) {
        const auto startAt = first.value(QStringLiteral("at")).toLongLong();
        const auto endAt = trail.last().toMap().value(QStringLiteral("at")).toLongLong();
        if (endAt > startAt) {
            const auto span = static_cast<int>((endAt - startAt) / 1000);
            if (span >= 1)
                seconds = span;
        }
    }

    QVariantMap shown {
        { QStringLiteral("id"), QStringLiteral("work.") + idOf(first) },
        { QStringLiteral("turn"), turnOf(first) },
        { QStringLiteral("starts"), starts },
        { QStringLiteral("kind"), QStringLiteral("work") },
        { QStringLiteral("computer"), first.value(QStringLiteral("computer")).toString() },
        { QStringLiteral("steps"), steps },
        { QStringLiteral("marks"), marks },
        { QStringLiteral("touched"), touched },
        { QStringLiteral("thoughts"), thoughts },
        { QStringLiteral("decisions"), decisions },
        { QStringLiteral("changedFiles"), changedFiles },
        { QStringLiteral("stepCount"), stepCount },
        { QStringLiteral("decisionCount"), static_cast<int>(decisions.size()) },
        { QStringLiteral("failedCount"), failedCount },
        { QStringLiteral("running"), active },
        { QStringLiteral("summary"), bodies.isEmpty() ? QString {} : DosiWords::summary(bodies) },
        { QStringLiteral("duration"), seconds > 0 ? QString::number(seconds) + QLatin1Char('s') : QString {} },
    };
    return shown;
}

QVariantList DosiModel::buildRows(const QDateTime& now) const
{
    QVariantList result;
    QHash<std::pair<QString, QString>, qsizetype> files;
    QVariant previous;
    QString shownDivider;
    const auto live = liveTurn();

    const auto emitDivider = [&](const QVariantMap& item) {
        const auto at = QDateTime::fromMSecsSinceEpoch(item.value(QStringLiteral("at")).toLongLong());
        const auto before = previous.isValid()
            ? QDateTime::fromMSecsSinceEpoch(previous.toMap().value(QStringLiteral("at")).toLongLong())
            : QDateTime {};
        if (!previous.isValid() || before.date() != at.date() || before.msecsTo(at) >= 3600 * 1000) {
            const auto label = DosiWords::day(at, now);
            if (label != shownDivider) {
                result.append(QVariantMap { { QStringLiteral("id"), QStringLiteral("divider.") + idOf(item) },
                    { QStringLiteral("kind"), QStringLiteral("divider") }, { QStringLiteral("label"), label } });
                shownDivider = label;
            }
        }
    };

    const auto appendFile = [&](const QVariantMap& item, const QVariantMap& matched, bool& starts) {
        const auto key = std::pair { matched.value(QStringLiteral("canvasId")).toString(),
            matched.value(QStringLiteral("key")).toString() };
        const auto output = bodyOf(item).value(QStringLiteral("output")).toString();
        if (const auto existing = files.constFind(key); existing != files.cend()) {
            if (!output.isEmpty()) {
                auto first = result.at(*existing).toMap();
                first.insert(QStringLiteral("outputs"), first.value(QStringLiteral("outputs")).toStringList() + QStringList { output });
                result[*existing] = first;
            }
            return;
        }
        auto entry = row(item, starts);
        starts = false;
        files.insert(key, result.size());
        result.append(entry);
    };

    qsizetype index = 0;
    while (index < m_items.size()) {
        const auto first = m_items.at(index).toMap();
        if (kindOf(first) == QStringLiteral("person")) {
            emitDivider(first);
            result.append(row(first, true));
            previous = first;
            ++index;
            continue;
        }

        QVariantList turnItems { first };
        const auto firstComp = first.value(QStringLiteral("computer")).toString();
        while (index + 1 < m_items.size()) {
            const auto next = m_items.at(index + 1).toMap();
            if (kindOf(next) == QStringLiteral("person") || turnOf(next) != turnOf(first)
                || next.value(QStringLiteral("computer")).toString() != firstComp)
                break;
            ++index;
            turnItems.append(next);
        }
        ++index;

        emitDivider(first);
        bool starts = !previous.isValid() || kindOf(previous) == QStringLiteral("person") || turnOf(previous) != turnOf(first);
        const bool isLiveTurn = !live.isEmpty() && live == turnOf(first);

        if (!isLiveTurn) {
            qsizetype finalTextIndex = -1;
            for (qsizetype i = turnItems.size() - 1; i >= 0; --i) {
                const auto content = bodyOf(turnItems.at(i));
                if (content.value(QStringLiteral("kind")).toString() == QStringLiteral("text")
                    && !content.value(QStringLiteral("text")).toString().isEmpty()) {
                    finalTextIndex = i;
                    break;
                }
            }
            QVariantList trail;
            QList<std::pair<QVariantMap, QVariantMap>> turnFiles;
            QVariantList openQuestions;
            QVariantList notices;
            QVariantMap finalText;

            for (qsizetype i = 0; i < turnItems.size(); ++i) {
                const auto item = turnItems.at(i).toMap();
                if (i == finalTextIndex) {
                    finalText = item;
                    continue;
                }
                if (fileReceipt(item)) {
                    if (const auto matched = confirmedCanvas(item); !matched.isEmpty()) {
                        turnFiles.append({ item, matched });
                        continue;
                    }
                }
                const auto content = bodyOf(item);
                const auto kind = content.value(QStringLiteral("kind")).toString();
                if (kind == QStringLiteral("reasoning")) {
                    if (!content.value(QStringLiteral("text")).toString().isEmpty())
                        trail.append(item);
                } else if (kind == QStringLiteral("tool")) {
                    trail.append(item);
                } else if (kind == QStringLiteral("text")) {
                    if (!content.value(QStringLiteral("text")).toString().isEmpty())
                        trail.append(item);
                } else if (kind == QStringLiteral("question")) {
                    if (openQuestion(content))
                        openQuestions.append(item);
                    else
                        trail.append(item);
                } else if (kind == QStringLiteral("notice")) {
                    notices.append(item);
                }
            }

            if (!trail.isEmpty()) {
                result.append(workRow(trail, starts));
                starts = false;
            }
            if (!finalText.isEmpty()) {
                result.append(row(finalText, starts));
                starts = false;
            }
            for (const auto& [item, matched] : turnFiles)
                appendFile(item, matched, starts);
            for (const auto& q : openQuestions) {
                result.append(row(q.toMap(), starts));
                starts = false;
            }
            for (const auto& n : notices) {
                result.append(row(n.toMap(), starts));
                starts = false;
            }
        } else {
            QVariantList work;
            const auto flushWork = [&] {
                if (work.isEmpty())
                    return;
                result.append(workRow(work, starts));
                starts = false;
                work.clear();
            };
            for (qsizetype i = 0; i < turnItems.size(); ++i) {
                const auto item = turnItems.at(i).toMap();
                if (fileReceipt(item)) {
                    if (const auto matched = confirmedCanvas(item); !matched.isEmpty()) {
                        flushWork();
                        appendFile(item, matched, starts);
                        continue;
                    }
                }
                const auto content = bodyOf(item);
                const auto kind = content.value(QStringLiteral("kind")).toString();
                if (kind == QStringLiteral("reasoning")) {
                    if (!content.value(QStringLiteral("text")).toString().isEmpty()) {
                        if (content.value(QStringLiteral("live")).toBool()) {
                            flushWork();
                            result.append(row(item, starts));
                            starts = false;
                        } else {
                            work.append(item);
                        }
                    }
                } else if (kind == QStringLiteral("tool")) {
                    work.append(item);
                } else if (kind == QStringLiteral("text")) {
                    if (content.value(QStringLiteral("live")).toBool() || i == turnItems.size() - 1) {
                        flushWork();
                        result.append(row(item, starts));
                        starts = false;
                    } else if (!content.value(QStringLiteral("text")).toString().isEmpty()) {
                        work.append(item);
                    }
                } else if (kind == QStringLiteral("question")) {
                    if (openQuestion(content)) {
                        flushWork();
                        result.append(row(item, starts));
                        starts = false;
                    } else {
                        work.append(item);
                    }
                } else if (kind == QStringLiteral("notice")) {
                    flushWork();
                    result.append(row(item, starts));
                    starts = false;
                }
            }
            flushWork();
        }
        previous = turnItems.last();
    }
    return result;
}

void DosiModel::rebuild(bool alwaysNotify)
{
    auto nextRows = buildRows(QDateTime::currentDateTime());
    QVariantMap nextQuestions;
    for (const auto& item : std::as_const(m_items)) {
        const auto content = bodyOf(item);
        if (!openQuestion(content))
            continue;
        const auto session = terminalId(content.value(QStringLiteral("terminal")).toString());
        if (session.isEmpty())
            continue;
        nextQuestions.insert(session, QVariantMap { { QStringLiteral("item"), idOf(item) },
            { QStringLiteral("question"), content.value(QStringLiteral("question")).toString() },
            { QStringLiteral("options"), content.value(QStringLiteral("options")).toStringList() },
            { QStringLiteral("multiple"), content.value(QStringLiteral("multiple")).toBool() } });
    }
    const auto& desktop = m_workspace.m_desktop;
    const auto nextSeen = desktop.dosiOpen() && desktop.sidebarOpen() && !m_items.isEmpty()
        ? turnOf(m_items.last())
        : m_seenTurn;
    if (!alwaysNotify && nextRows == m_rows && nextQuestions == m_terminalQuestions && nextSeen == m_seenTurn)
        return;
    m_rows = std::move(nextRows);
    showRows();
    m_terminalQuestions = std::move(nextQuestions);
    m_seenTurn = nextSeen;
    emit changed();
}

void DosiModel::refreshSeen()
{
    const auto& desktop = m_workspace.m_desktop;
    if (!desktop.dosiOpen() || !desktop.sidebarOpen() || m_items.isEmpty() || m_seenTurn == turnOf(m_items.last()))
        return;
    m_seenTurn = turnOf(m_items.last());
    emit changed();
}

void DosiModel::reset()
{
    ++m_fileGeneration;
    m_files.clear();
    endFileSend();
    m_snapshot = {};
    m_items.clear();
    m_rows.clear();
    showRows();
    m_terminalQuestions.clear();
    m_touches.clear();
    m_touched.clear();
    m_instructions.clear();
    m_memory.clear();
    m_pending.clear();
    m_seenTurn.clear();
    m_primed = false;
    m_earlier = false;
    m_loadingEarlier = false;
    setDraft({});
    emit changed();
    emit touchesChanged();
    emit instructionsChanged();
    emit memoryChanged();
}

}
