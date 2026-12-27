#include "presentation/canvas/CanvasModel.hpp"
#include "presentation/agents/AgentPictures.hpp"
#include "presentation/Link.hpp"
#include "presentation/chat/UnsentWords.hpp"
#include "runtime/CommandSink.hpp"
#include "runtime/RuntimeCall.hpp"

#include <kodosi_runtime.h>

#include <QBuffer>
#include <QCoreApplication>
#include <QDir>
#include <QJSValue>
#include <QJsonArray>
#include <QJsonDocument>
#include <QPointer>
#include <QSet>
#include <QThreadPool>

#include <algorithm>
#include <memory>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
const auto browserItem = u"browser"_s;
const auto screenItem = u"screen"_s;
const auto codeItem = u"code"_s;

QStringList identityOf(const Session& session, const CommandSink::Account& account)
{
    // A reconnect may replace the remote incarnation. writableCode still checks every page's run.
    QStringList identity { account.userId, QString::number(static_cast<qulonglong>(account.epoch)), session.hostDeviceId, session.ownerUserId };
    if (session.local() || session.ownerUserId.isEmpty() || session.hostDeviceId.isEmpty())
        identity.append(session.incarnationId);
    return identity;
}

/// What the runtime's canvas view reads of a canvas.
QJsonObject seenOf(const QJsonObject& canvas, bool code)
{
    QJsonArray files;
    for (const auto& item : canvas["items"_L1].toArray())
        files.append(QJsonObject { { u"key"_s, item["key"_L1] }, { u"changed"_s, item["changed"_L1] } });
    QJsonObject seen { { u"files"_s, files }, { screenItem, canvas[screenItem].isObject() } };
    if (code)
        seen.insert(codeItem, canvas[codeItem]["at"_L1].toInteger());
    if (const auto browser = canvas[browserItem]; browser.isObject())
        seen.insert(browserItem, browser["changed"_L1]);
    for (const auto field : { "open"_L1, "change"_L1, "restored"_L1, "marks"_L1 }) {
        if (canvas.contains(field))
            seen.insert(field, canvas[field]);
    }
    return seen;
}

QString answerOf(const auto& ask)
{
    return QString::fromUtf8(runtimeAnswer(ask).value_or(QByteArray {}));
}
}

CanvasModel::CanvasModel(CommandSink& commands, SessionCatalogModel& sessions, Links& links, quint64 started, QObject* parent)
    : QObject(parent)
    , m_commands(commands)
    , m_sessions(sessions)
    , m_links(links)
    , m_started(started)
{
    m_codeTimer.setSingleShot(true);
    connect(&m_codeTimer, &QTimer::timeout, this, &CanvasModel::flushCodeDrafts);
    connect(&sessions, &SessionCatalogModel::received, this, &CanvasModel::observe);
    connect(&sessions, &SessionCatalogModel::dosiCanvasesChanged, this, &CanvasModel::observe);
}

void CanvasModel::setCodeEnabled(bool enabled)
{
    if (std::exchange(m_codeEnabled, enabled) != enabled)
        observe();
}

QStringList CanvasModel::codeDrafts() const
{
    QStringList drafts;
    for (const auto& [id, canvas] : m_canvases.asKeyValueRange()) {
        if (canvas.code.contains(u"draft"_s) || canvas.code.contains(u"waiting"_s))
            drafts.append(id);
    }
    return drafts;
}

// Read on first use, before the page receives its buffer. Ignore a late reply if
// a newer page already loaded, edited or discarded the draft.
void CanvasModel::restoreCode(const QString& sessionId, const QString& run, const QJSValue& done)
{
    const auto* state = writableCode(sessionId, run);
    if (!state || state->contains(u"checked"_s)) {
        done.call({ state != nullptr });
        return;
    }
    const QJsonObject ask { { u"sessionId"_s, sessionId }, { u"incarnationId"_s, run } };
    m_commands.ask("codeDraft.read"_L1, ask, this,
        [this, sessionId, run, done, account = m_commands.account()](const CommandSink::Answer& answer) {
            auto* next = account == m_commands.account() ? writableCode(sessionId, run) : nullptr;
            if (next && answer && !next->contains(u"checked"_s)) {
                next->insert(u"checked"_s, true);
                const auto draft = answer->value("draft"_L1).toObject();
                next->remove(u"waiting"_s);
                if (!draft.isEmpty())
                    next->insert(u"draft"_s, draft.toVariantMap());
                emit codeDraftsChanged();
            }
            done.call({ next != nullptr && answer.has_value() });
        });
}

void CanvasModel::recoverCode(const QString& sessionId, const QString& run, const QString& root, const QString& claim,
    bool discard, const QJSValue& done)
{
    const auto* state = writableCode(sessionId, run);
    if (!state || state->contains(u"draft"_s)) {
        done.call({ false, QString {} });
        return;
    }
    const QJsonObject ask { { u"sessionId"_s, sessionId }, { u"incarnationId"_s, run }, { u"folder"_s, root },
        { u"claim"_s, claim.isEmpty() ? QJsonValue(QJsonValue::Null) : QJsonValue(claim) }, { u"discard"_s, discard } };
    m_commands.ask("codeDraft.recover"_L1, ask, this,
        [this, sessionId, run, done, account = m_commands.account()](const CommandSink::Answer& answer) {
            auto* next = account == m_commands.account() ? writableCode(sessionId, run) : nullptr;
            if (!next || !answer || next->contains(u"draft"_s)) {
                done.call({ false, QString {} });
                return;
            }
            auto reply = answer->value("draft"_L1).toObject();
            if (!reply.isEmpty()) {
                next->insert(u"draft"_s, reply.toVariantMap());
                emit codeDraftsChanged();
            } else if (answer->value("id"_L1).isString()) {
                reply = { { u"id"_s, answer->value("id"_L1) }, { u"path"_s, answer->value("path"_L1) } };
            }
            done.call({ true, reply.isEmpty() ? QString {} : QString::fromUtf8(QJsonDocument(reply).toJson(QJsonDocument::Compact)) });
        });
}

void CanvasModel::flushCodeDrafts()
{
    m_codeTimer.stop();
    for (auto [id, canvas] : m_canvases.asKeyValueRange()) {
        if (!std::exchange(canvas.codeDirty, false))
            continue;
        const auto* session = m_sessions.session(id);
        if (!session || session->blocked() || canvas.codeIdentity != identityOf(*session, m_commands.account()))
            continue;
        const auto draft = canvas.code.value(u"draft"_s).toMap();
        const QJsonValue value = draft.isEmpty() ? QJsonValue(QJsonValue::Null) : QJsonValue(QJsonObject::fromVariantMap(draft));
        m_commands.perform("codeDraft.save"_L1,
            { { u"sessionId"_s, id }, { u"incarnationId"_s, session->incarnationId }, { u"draft"_s, value } });
    }
}

QVariantMap CanvasModel::codeState(const QString& sessionId) const
{
    const auto* session = m_sessions.session(sessionId);
    const auto canvas = m_canvases.constFind(sessionId);
    if (!m_codeEnabled || !session || session->dosi || session->blocked() || canvas == m_canvases.cend()
        || canvas->codeIdentity != identityOf(*session, m_commands.account()))
        return {};
    return canvas->code;
}

QVariantMap* CanvasModel::writableCode(const QString& sessionId, const QString& run)
{
    const auto* session = m_sessions.session(sessionId);
    auto canvas = m_canvases.find(sessionId);
    if (!m_codeEnabled || !session || session->dosi || session->blocked() || session->incarnationId != run || canvas == m_canvases.end())
        return nullptr;
    canvas->codeIdentity = identityOf(*session, m_commands.account());
    return &canvas->code;
}

void CanvasModel::visitedCode(const QString& sessionId, const QString& run, const QVariantMap& route, double acceptedAt)
{
    auto* state = writableCode(sessionId, run);
    if (!state)
        return;
    const auto kind = route.value(u"kind"_s).toString();
    if (kind != "file"_L1 && kind != "diff"_L1 && kind != "commit"_L1)
        return;
    QVariantMap location { { u"kind"_s, kind }, { u"staged"_s, route.value(u"staged"_s).toBool() } };
    for (const auto& key : { u"root"_s, u"path"_s, u"commit"_s }) {
        if (const auto text = route.value(key).toString(); !text.isEmpty() && text.size() <= 32768)
            location.insert(key, text);
    }
    if (!location.contains(u"root"_s))
        return;
    const int top = route.value(u"top"_s).toInt();
    if (top > 0) location.insert(u"top"_s, top);
    state->insert(u"route"_s, location);
    if (acceptedAt > state->value(u"acceptedAt"_s).toDouble())
        state->insert(u"acceptedAt"_s, acceptedAt);
}

bool CanvasModel::keepCodeDraft(const QString& sessionId, const QString& run, const QVariantMap& draft)
{
    auto* state = writableCode(sessionId, run);
    if (!state)
        return false;
    const bool hadDraft = state->contains(u"draft"_s);
    if (!draft.isEmpty()) {
        const auto valid = [&draft](const QString& name, qsizetype limit, bool empty = false) {
            const auto part = draft.value(name);
            return part.metaType().id() == QMetaType::QString && part.toString().size() <= limit && (empty || !part.toString().isEmpty());
        };
        if (draft.size() != 4 || !valid(u"text"_s, 8 * 1024 * 1024, true) || !valid(u"path"_s, 8192)
            || !valid(u"version"_s, 128) || !valid(u"root"_s, 32768))
            return false;
        state->insert(u"draft"_s, draft);
    } else {
        state->remove(u"draft"_s);
    }
    state->insert(u"checked"_s, true);
    m_canvases[sessionId].codeDirty = true;
    if (draft.isEmpty() || !hadDraft)
        flushCodeDrafts();
    else if (!m_codeTimer.isActive())
        m_codeTimer.start(250);
    if (hadDraft != !draft.isEmpty())
        emit codeDraftsChanged();
    return true;
}

void CanvasModel::observe()
{
    if (m_codeEnabled && !m_codeListed && m_sessions.complete()) {
        m_codeListed = true;
        m_commands.ask("codeDraft.list"_L1, {}, this, [this, account = m_commands.account()](const CommandSink::Answer& answer) {
            if (!answer || account != m_commands.account())
                return;
            for (const auto& saved : answer->value("ids"_L1).toArray()) {
                const auto id = saved.toString();
                if (const auto* session = m_sessions.session(id)) {
                    auto* state = writableCode(id, session->incarnationId);
                    if (state && !state->contains(u"checked"_s))
                        state->insert(u"waiting"_s, true);
                }
            }
            emit codeDraftsChanged();
        });
    }
    bool lostDraft = false;
    QSet<QString> there;
    QVariantMap windows;
    for (const auto* session : m_sessions.canvasOwners()) {
        there.insert(session->id);
        if (const auto window = session->entry["window"_L1].toObject(); !window.isEmpty())
            windows.insert(session->id, window.toVariantMap());
        auto& canvas = m_canvases[session->id];
        if (!canvas.code.isEmpty() && (session->blocked() || canvas.codeIdentity != identityOf(*session, m_commands.account()))) {
            lostDraft |= canvas.code.contains(u"draft"_s) || canvas.code.contains(u"waiting"_s);
            canvas.codeDirty = false;
            canvas.code.clear();
            canvas.codeIdentity.clear();
        }
        if (session->canvas[browserItem]["state"_L1] != "asleep"_L1)
            canvas.woken = false;
        QJsonObject action { { u"type"_s, u"observe"_s }, { u"connected"_s, session->connected } };
        const bool code = m_codeEnabled && !session->dosi && !session->blocked();
        if (code || !session->canvas.isEmpty())
            action.insert("canvas"_L1, seenOf(session->canvas, code));
        if (session->local())
            action.insert("started"_L1, static_cast<qint64>(m_started));
        if (canvas.seen != action) {
            canvas.seen = action;
            step(session->id, action);
        }
    }
    m_canvases.removeIf([&](const auto& entry) {
        if (there.contains(entry.key()))
            return false;
        lostDraft |= entry.value().code.contains(u"draft"_s) || entry.value().code.contains(u"waiting"_s);
        return true;
    });
    if (lostDraft)
        emit codeDraftsChanged();
    if (m_desktopWindows != windows) {
        m_desktopWindows = std::move(windows);
        emit desktopChanged();
    }
    if (m_views.removeIf([&there](const auto& entry) { return !there.contains(entry.key()); }) > 0)
        emit changed();
}

// Takes one action on a session's canvas view through the runtime, which owns the rule
// (runtime/src/canvas/view.rs), and keeps what it says to draw.
QJsonObject CanvasModel::step(const QString& sessionId, const QJsonObject& action)
{
    auto& canvas = m_canvases[sessionId];
    auto next = runtimeStep(kodosi_canvas_step, canvas.view, action);
    if (next.isEmpty())
        return {};
    if (const auto current = next.value("drawn"_L1)["current"_L1]; m_watched.value(sessionId) > 0 && current.isString()) {
        const auto seen = runtimeStep(kodosi_canvas_step, next["view"_L1].toObject(), { { u"type"_s, u"saw"_s }, { u"key"_s, current } });
        for (const auto part : { "view"_L1, "drawn"_L1 })
            next.insert(part, seen[part]);
    }
    canvas.view = next["view"_L1].toObject();
    const auto drawn = next["drawn"_L1].toObject().toVariantMap();
    if (m_views.value(sessionId) != drawn) {
        m_views.insert(sessionId, drawn);
        emit changed();
    }
    return next;
}

void CanvasModel::pick(const QString& sessionId, const QString& key)
{
    step(sessionId, { { u"type"_s, u"pick"_s }, { u"key"_s, key } });
}

bool CanvasModel::showsSomething(const QString& sessionId) const
{
    const auto* session = m_sessions.session(sessionId);
    if (!session)
        return false;
    const auto view = m_views.value(sessionId).toMap();
    return view.value(u"emptyFiles"_s).toBool() || view.value(u"current"_s).toString() == codeItem
        || !session->canvas["items"_L1].toArray().isEmpty() || holds(sessionId, browserItem) || holds(sessionId, screenItem);
}

void CanvasModel::show(const QString& sessionId, const QString& section)
{
    auto& canvas = m_canvases[sessionId];
    const bool video = section == browserItem || section == screenItem;
    canvas.fresh = video && !holds(sessionId, section);
    canvas.chosen = video ? section : QString {};
    const bool fresh = canvas.fresh;
    if (video)
        emit videoChosen(sessionId, section);
    step(sessionId, { { u"type"_s, fresh ? u"expect"_s : u"show"_s }, { u"kind"_s, section } });
    if (fresh && section == browserItem)
        wake(sessionId);
    else if (fresh)
        expect(sessionId, { { u"type"_s, u"showScreen"_s } });
}

void CanvasModel::open(const QString& sessionId, const QString& section)
{
    if (section.isEmpty())
        step(sessionId, { { u"type"_s, u"open"_s } });
    else
        show(sessionId, section);
}

void CanvasModel::showShelf(const QString& sessionId, bool shown)
{
    step(sessionId, { { u"type"_s, u"shelf"_s }, { u"shown"_s, shown } });
}

void CanvasModel::watch(const QString& sessionId, bool shown)
{
    m_watched[sessionId] += shown ? 1 : -1;
    if (const auto current = m_views.value(sessionId).toMap().value(u"current"_s).toString(); shown && !current.isEmpty())
        step(sessionId, { { u"type"_s, u"saw"_s }, { u"key"_s, current } });
}

void CanvasModel::reveal(const QString& sessionId, const QString& key)
{
    step(sessionId, { { u"type"_s, u"reveal"_s }, { u"key"_s, key } });
}

bool CanvasModel::follow(const QString& sessionId, bool open, bool opens)
{
    return step(sessionId, { { u"type"_s, u"follow"_s }, { u"open"_s, open }, { u"opens"_s, opens } })["revealed"_L1].toBool();
}

void CanvasModel::closeCanvas(const QString& sessionId)
{
    m_canvases[sessionId].chosen.clear();
    step(sessionId, { { u"type"_s, u"shut"_s } });
}

bool CanvasModel::hostsSession(const QString& sessionId) const
{
    const auto* session = m_sessions.session(sessionId);
    return session && session->local();
}

bool CanvasModel::holds(const QString& sessionId, const QString& key) const
{
    const auto* session = m_sessions.session(sessionId);
    if (!session)
        return false;
    if (key == browserItem || key == screenItem)
        return session->canvas[key].isObject();
    return std::ranges::any_of(session->canvas["items"_L1].toArray(), [&key](const QJsonValue& item) { return item["key"_L1] == key; });
}

bool CanvasModel::takeChoice(const QString& sessionId, const QString& section)
{
    const auto canvas = m_canvases.find(sessionId);
    if (canvas == m_canvases.end() || canvas->chosen != section)
        return false;
    canvas->chosen.clear();
    return true;
}

bool CanvasModel::opensBrowser(const QString& sessionId) const
{
    const auto canvas = m_canvases.constFind(sessionId);
    return canvas != m_canvases.cend() && canvas->fresh && canvas->chosen == browserItem;
}

void CanvasModel::expect(const QString& sessionId, const QJsonObject& request)
{
    m_commands.ask("canvas.request"_L1, { { u"sessionId"_s, sessionId }, { u"request"_s, request } }, this,
        [this, sessionId](const CommandSink::Answer& answer) {
            if (answer)
                return;
            // Nothing comes that the canvas could wait for.
            if (m_views.value(sessionId).toMap().value(u"opening"_s).toBool()) {
                m_canvases[sessionId].chosen.clear();
                step(sessionId, { { u"type"_s, u"expect"_s } });
            }
            m_commands.report(answer.error());
        });
}

void CanvasModel::wake(const QString& sessionId)
{
    expect(sessionId, { { u"type"_s, u"act"_s }, { u"action"_s, QJsonObject { { u"do"_s, u"wake"_s } } } });
}

void CanvasModel::wakeAsleep(const QString& sessionId)
{
    const auto* session = m_sessions.session(sessionId);
    const auto browser = session ? session->canvas[browserItem].toObject() : QJsonObject {};
    auto& canvas = m_canvases[sessionId];
    if (browser["state"_L1] != "asleep"_L1 || !browser["problem"_L1].toString().isEmpty() || canvas.woken)
        return;
    const QJsonObject wakes { { u"type"_s, u"act"_s }, { u"action"_s, QJsonObject { { u"do"_s, u"wake"_s } } } };
    canvas.woken = m_commands.send("canvas.request"_L1, { { u"sessionId"_s, sessionId }, { u"request"_s, wakes } }).has_value();
}

void CanvasModel::request(const QString& sessionId, const QJsonObject& request)
{
    m_commands.perform("canvas.request"_L1, { { u"sessionId"_s, sessionId }, { u"request"_s, request } });
}

void CanvasModel::remove(const QString& sessionId, const QString& key)
{
    request(sessionId, { { u"type"_s, u"remove"_s }, { u"keys"_s, QJsonArray { key } } });
}

void CanvasModel::removeAll(const QString& sessionId)
{
    request(sessionId, { { u"type"_s, u"remove"_s }, { u"keys"_s, QJsonArray {} } });
}

void CanvasModel::trash(const QString& sessionId, const QString& key)
{
    request(sessionId, { { u"type"_s, u"trash"_s }, { u"key"_s, key } });
}

bool CanvasModel::attach(const QString& sessionId, const QUrl& file)
{
    return attach(sessionId, file, false, [this, sessionId](const QString& key) {
        if (!key.isEmpty())
            bring(sessionId, key);
    });
}

void CanvasModel::bring(const QString& sessionId, const QString& key)
{
    m_canvases[sessionId].chosen.clear();
    reveal(sessionId, key);
}

void CanvasModel::giveFiles(const QString& sessionId, const QString& chooser, const QList<QUrl>& files)
{
    // The page gets every file that was chosen, in that order, or none.
    struct Giving {
        QStringList keys;
        qsizetype waiting;
    };
    const auto giving = std::make_shared<Giving>(QStringList(files.size()), files.size());
    const auto give = [this, sessionId, chooser, giving] {
        if (giving->waiting == 0)
            emit filesGiven(sessionId, chooser, giving->keys.contains(QString {}) ? QStringList {} : giving->keys);
    };
    give();
    for (qsizetype i = 0; i < files.size(); ++i) {
        attach(sessionId, files.at(i), true, [giving, give, i](const QString& key) {
            giving->keys[i] = key;
            --giving->waiting;
            give();
        });
    }
}

bool CanvasModel::attach(const QString& sessionId, const QUrl& file, bool toPage, std::function<void(const QString& key)> done)
{
    if (!file.isLocalFile()) {
        m_commands.report({ .message = unreadableFile(), .cause = {} });
        done({});
        return false;
    }
    const QJsonObject fields { { u"sessionId"_s, sessionId }, { u"path"_s, QDir::toNativeSeparators(file.toLocalFile()) },
        { u"page"_s, toPage } };
    return !m_commands.ask("canvas.attach"_L1, fields, this, [this, done = std::move(done)](const CommandSink::Answer& answer) {
        if (!answer)
            m_commands.report(answer.error());
        done(answer ? answer->value("answer"_L1)["key"_L1].toString() : QString {});
    }).isEmpty();
}

QString CanvasModel::shownAt(const QString& sessionId, const QString& link) const
{
    const auto* session = m_sessions.session(sessionId);
    if (!session)
        return {};
    const auto listed = [](const QJsonValue& entries, QLatin1StringView field) {
        QStringList values;
        for (const auto& entry : entries.toArray())
            values.append(entry[field].toString());
        return values.join(u'\n').toUtf8();
    };
    const auto address = link.toUtf8();
    const auto home = session->canvas["home"_L1].toString().toUtf8();
    const auto files = listed(session->canvas["items"_L1], "key"_L1);
    const auto pages = listed(session->canvas[browserItem]["tabs"_L1], "url"_L1);
    return answerOf([&](std::uint8_t* out, std::uintptr_t capacity) {
        return kodosi_canvas_link(runtimeBytes(address), runtimeSize(address), runtimeBytes(home), runtimeSize(home),
            runtimeBytes(files), runtimeSize(files), runtimeBytes(pages), runtimeSize(pages), out, capacity);
    });
}

void CanvasModel::follow(const QString& sessionId, const QString& link, bool onCanvas)
{
    const auto* session = m_sessions.session(sessionId);
    const auto decision = decideLink(link, session && !session->local() ? session->hostLabel : QString {});
    if (!session || decision.action != LinkDecision::Action::Show) {
        m_links.follow(decision, onCanvas);
        return;
    }
    const QJsonObject request { { u"type"_s, u"show"_s }, { u"link"_s, link } };
    m_commands.ask("canvas.request"_L1, { { u"sessionId"_s, sessionId }, { u"request"_s, request } }, this,
        [this, sessionId](const CommandSink::Answer& answer) {
            if (!answer) {
                m_commands.report(answer.error());
                return;
            }
            bring(sessionId, answer->value("answer"_L1)["key"_L1].toString());
            emit fileShown(sessionId);
        });
}

QString CanvasModel::address(const QString& sessionId, const QString& key) const
{
    const auto* session = m_sessions.session(sessionId);
    if (!session || key != browserItem)
        return {};
    const auto tabs = session->canvas[browserItem]["tabs"_L1].toArray();
    const auto active = std::ranges::find_if(tabs, [](const auto& tab) { return tab["active"_L1].toBool(); });
    return active == tabs.end() ? QString {} : (*active)["url"_L1].toString();
}

QString CanvasModel::question(const QString& sessionId, const QString& key, const QString& words) const
{
    const auto* session = m_sessions.session(sessionId);
    const auto folder = (session ? session->workingDirectory : QString {}).toUtf8();
    const auto place = key.toUtf8();
    const auto page = address(sessionId, key).toUtf8();
    const auto said = words.toUtf8();
    return answerOf([&](std::uint8_t* out, std::uintptr_t capacity) {
        return kodosi_canvas_question(runtimeBytes(folder), runtimeSize(folder), runtimeBytes(place), runtimeSize(place),
            runtimeBytes(page), runtimeSize(page), runtimeBytes(said), runtimeSize(said), out, capacity);
    });
}

bool CanvasModel::look(const QString& sessionId, bool typing)
{
    return step(sessionId, { { u"type"_s, u"look"_s }, { u"typing"_s, typing } })["marks"_L1].toBool();
}

void CanvasModel::putAwayMarks(const QString& sessionId, const QString& key, bool drawn)
{
    step(sessionId, { { u"type"_s, u"putAway"_s }, { u"key"_s, key }, { u"drawn"_s, drawn } });
}

UnsentWords* CanvasModel::unsentWords(const QString& sessionId, const QString& key)
{
    auto* words = new UnsentWords(m_commands);
    words->open({ { u"in"_s, u"marks"_s }, { u"sessionId"_s, sessionId }, { u"key"_s, key } });
    return words;
}

void CanvasModel::mark(
    const QString& sessionId, const QString& run, const QString& key, const QVariantMap& question, const QJSValue& done)
{
    const auto pictures = question[u"pictures"_s].toStringList();
    QStringList files(pictures.size());
    std::ranges::generate(files, agentPictureFile);
    auto fields = QJsonObject::fromVariantMap(question);
    fields[u"sessionId"_s] = sessionId;
    fields[u"expectedRuntimeIncarnationId"_s] = run;
    fields[u"key"_s] = key;
    fields[u"pictures"_s] = QJsonArray::fromStringList(files);
    // Only this thread may touch `done`. The other one carries it.
    QThreadPool::globalInstance()->start([owner = QPointer(this), pictures, files, fields, done = std::make_shared<QJSValue>(done)]() mutable {
        bool ready = true;
        for (qsizetype i = 0; ready && i < files.size(); ++i) {
            QBuffer source;
            source.setData(QByteArray::fromBase64(pictures.at(i).toLatin1()));
            source.open(QIODevice::ReadOnly);
            ready = readyPicture(source, files.at(i)).has_value();
        }
        QMetaObject::invokeMethod(QCoreApplication::instance(), [owner, files, fields, ready, done = std::move(done)] {
            if (!owner)
                return;
            const auto end = [owner, files, done](const CommandSink::Answer& answer) {
                removePictureFiles(files);
                if (!answer)
                    owner->m_commands.report(answer.error());
                done->call({ answer.has_value() });
            };
            if (ready)
                owner->m_commands.ask("canvas.mark"_L1, fields, owner, end);
            else
                end(std::unexpected(Refusal { .message = unreadablePicture(), .cause = {} }));
        });
    });
}

QString CanvasModel::controlledSession() const
{
    const auto sessions = m_desktopWindows.keys();
    const auto here = std::ranges::find_if(sessions, [this](const QString& id) { return hostsSession(id); });
    return here == sessions.end() ? QString {} : *here;
}

void CanvasModel::stopControl()
{
    if (const auto id = controlledSession(); !id.isEmpty())
        desktopIntent(id, { { u"do"_s, u"stop"_s }, { u"run"_s, m_desktopWindows[id].toMap()[u"run"_s] } });
}

void CanvasModel::desktopIntent(const QString& sessionId, const QVariantMap& intent)
{
    if (m_desktopWindows.value(sessionId).toMap()[u"run"_s] == intent[u"run"_s])
        request(sessionId, { { u"type"_s, u"desktop"_s }, { u"intent"_s, QJsonObject::fromVariantMap(intent) } });
}

void CanvasModel::reset()
{
    const bool lostDraft = !codeDrafts().isEmpty();
    m_codeListed = false;
    m_canvases.clear();
    m_views.clear();
    m_desktopWindows.clear();
    if (lostDraft)
        emit codeDraftsChanged();
    emit desktopChanged();
    emit changed();
}
}
