#include "presentation/DesktopStateModel.hpp"
#include "app/AppActivation.hpp"
#include "presentation/CanvasModel.hpp"
#include "presentation/SessionCatalogModel.hpp"
#include <QDebug>
#include <QEvent>
#include <QGuiApplication>
#include <QJsonDocument>
#include <QScreen>
#include <QWindow>
#include <algorithm>
#include <kodosi_runtime.h>
#include <utility>

namespace kodosi {
namespace {
QJsonObject act(QLatin1StringView type, const QString& id = {})
{
    QJsonObject action { { QStringLiteral("type"), type } };
    if (!id.isEmpty())
        action.insert(QStringLiteral("id"), id);
    return action;
}

QJsonObject stepped(const QJsonObject& stage, const QJsonObject& action)
{
    const auto before = QJsonDocument(stage).toJson(QJsonDocument::Compact);
    const auto asked = QJsonDocument(action).toJson(QJsonDocument::Compact);
    QByteArray reply(16384, Qt::Uninitialized);
    const auto run = [&] {
        return kodosi_stage_step(
            reinterpret_cast<const uint8_t*>(before.constData()), static_cast<uintptr_t>(before.size()),
            reinterpret_cast<const uint8_t*>(asked.constData()), static_cast<uintptr_t>(asked.size()),
            reinterpret_cast<uint8_t*>(reply.data()), static_cast<uintptr_t>(reply.size()));
    };
    auto length = run();
    if (length > reply.size()) {
        reply.resize(static_cast<qsizetype>(length));
        length = run();
    }
    if (length < 0 || length > reply.size()) {
        qWarning().noquote() << QStringLiteral("The stage could not take the step %1: error %2")
                                    .arg(action[QStringLiteral("type")].toString())
                                    .arg(length);
        return {};
    }
    return QJsonDocument::fromJson(reply.first(static_cast<qsizetype>(length))).object();
}

bool holds(const QJsonArray& effects, QLatin1StringView type)
{
    return std::ranges::any_of(
        effects, [type](const auto& effect) { return effect[QStringLiteral("type")].toString() == type; });
}

QStringList named(const QJsonArray& effects, QLatin1StringView type)
{
    QStringList ids;
    for (const auto& effect : effects) {
        if (effect[QStringLiteral("type")].toString() != type)
            continue;
        if (const auto id = effect[QStringLiteral("id")].toString(); !id.isEmpty())
            ids.append(id);
        ids.append(effect[QStringLiteral("ids")].toVariant().toStringList());
    }
    return ids;
}
}
DesktopStateModel::DesktopStateModel(std::unique_ptr<QSettings> settings, QObject* parent)
    : QObject(parent)
    , m_settings(std::move(settings))
{
    m_sidebarOpen = m_settings->value(QStringLiteral("window/sidebar"), true).toBool();
    m_projectsCollapsed = m_settings->value(QStringLiteral("window/projectsCollapsed"), false).toBool();
    m_dosiOpen = m_settings->value(QStringLiteral("window/dosi"), false).toBool();
    m_listWidth = std::clamp(m_settings->value(QStringLiteral("window/sidebarWidth"), 252.0).toDouble(), 220.0, 380.0);
    m_dosiWidth = std::clamp(m_settings->value(QStringLiteral("window/dosiWidth"), 420.0).toDouble(), 340.0, 640.0);
    const auto layout = m_settings->value(QStringLiteral("window/stageLayout"), QStringLiteral("focus")).toString();
    m_mode = layout == QStringLiteral("grid") ? Grid : Focus;
    m_stage.insert(QStringLiteral("layout"), m_mode == Grid ? QStringLiteral("grid") : QStringLiteral("single"));
    m_windowSave.setSingleShot(true);
    m_windowSave.setInterval(500);
    connect(&m_windowSave, &QTimer::timeout, this, &DesktopStateModel::saveWindow);
}
DesktopStateModel::~DesktopStateModel()
{
    saveWindow();
}
void DesktopStateModel::setActiveView(ActiveView value)
{
    if (m_activeView == value)
        return;
    m_activeView = value;
    setDosiCanvasShown(false);
    emit activeViewChanged();
}
void DesktopStateModel::setSidebarOpen(bool value)
{
    if (m_sidebarOpen == value)
        return;
    m_sidebarOpen = value;
    m_settings->setValue(QStringLiteral("window/sidebar"), value);
    emit sidebarOpenChanged();
    emit sidebarWidthChanged();
}
void DesktopStateModel::setProjectsCollapsed(bool value)
{
    if (m_projectsCollapsed == value)
        return;
    m_projectsCollapsed = value;
    m_settings->setValue(QStringLiteral("window/projectsCollapsed"), value);
    emit projectsCollapsedChanged();
}
void DesktopStateModel::setDosiOpen(bool value)
{
    if (m_dosiOpen == value)
        return;
    m_dosiOpen = value;
    m_settings->setValue(QStringLiteral("window/dosi"), value);
    if (!value)
        setDosiCanvasShown(false);
    emit dosiOpenChanged();
    emit sidebarWidthChanged();
}
void DesktopStateModel::setDosiCanvasShown(bool value)
{
    if (m_dosiCanvasShown == value)
        return;
    m_dosiCanvasShown = value;
    emit dosiCanvasChanged();
}
void DesktopStateModel::setDosiCanvasComputer(const QString& value)
{
    if (m_dosiCanvasComputer == value)
        return;
    m_dosiCanvasComputer = value;
    emit dosiCanvasChanged();
}
void DesktopStateModel::setDosiComposing(bool value)
{
    if (m_dosiComposing == value)
        return;
    m_dosiComposing = value;
    emit dosiComposingChanged();
}
void DesktopStateModel::setDosiOn(bool value)
{
    if (m_dosiOn == value)
        return;
    m_dosiOn = value;
    if (!value)
        setDosiOpen(false);
    emit dosiOnChanged();
}
void DesktopStateModel::openDosi()
{
    if (!m_dosiOn)
        return;
    setSidebarOpen(true);
    setDosiOpen(true);
}
void DesktopStateModel::toggleDosi()
{
    if (m_dosiOpen && m_sidebarOpen)
        setDosiOpen(false);
    else
        openDosi();
}
qreal DesktopStateModel::sidebarWidth() const
{
    return !m_sidebarOpen ? 78 : m_dosiOpen ? m_dosiWidth : m_listWidth;
}
void DesktopStateModel::resizeSidebar(qreal width)
{
    if (!m_sidebarOpen)
        return;
    auto& stored = m_dosiOpen ? m_dosiWidth : m_listWidth;
    const auto next = m_dosiOpen ? std::clamp(width, 340.0, 640.0) : std::clamp(width, 220.0, 380.0);
    if (qFuzzyCompare(stored, next))
        return;
    stored = next;
    m_settings->setValue(m_dosiOpen ? QStringLiteral("window/dosiWidth") : QStringLiteral("window/sidebarWidth"), next);
    emit sidebarWidthChanged();
}
void DesktopStateModel::attachSessionCatalog(SessionCatalogModel* sessions)
{
    if (m_sessions)
        disconnect(m_sessions, nullptr, this, nullptr);
    m_sessions = sessions;
    if (sessions)
        connect(sessions, &SessionCatalogModel::authoritativeSnapshotApplied, this,
            &DesktopStateModel::reconcile);
}
void DesktopStateModel::attachCanvas(CanvasModel* canvas)
{
    m_canvasModel = canvas;
}
bool DesktopStateModel::stageSession(const QString& id, bool revealStage)
{
    if (!m_sessions)
        return false;
    const auto session = m_sessions->presentationSession(id);
    if (!session || !session->canOpen)
        return false;
    const auto effects = step(showing(id));
    if (!m_staged.contains(id)) {
        if (holds(effects, QLatin1StringView("full")))
            reportFullStage();
        return false;
    }
    for (const auto& leaving : named(effects, QLatin1StringView("madeRoom")))
        emit madeRoom(leaving);
    if (revealStage) setActiveView(Sessions);
    clearError();
    return true;
}
bool DesktopStateModel::hasRoom(const QString& id) const
{
    return !holds(stepped(m_stage, showing(id))[QStringLiteral("effects")].toArray(), QLatin1StringView("full"));
}
bool DesktopStateModel::roomFor(const QString& id)
{
    if (hasRoom(id))
        return true;
    reportFullStage();
    return false;
}
void DesktopStateModel::reportFullStage()
{
    m_error = tr("Six sessions are open. Minimize one to open another.");
    emit lastErrorChanged();
}
bool DesktopStateModel::selectSession(const QString& id)
{
    if (!m_staged.contains(id))
        return stageSession(id, false);
    step(act(QLatin1StringView("select"), id));
    clearError();
    return true;
}
void DesktopStateModel::selectAdjacentSession(int offset)
{
    auto action = act(QLatin1StringView("step"));
    action.insert(QStringLiteral("offset"), offset);
    step(action);
    clearError();
}
void DesktopStateModel::openCanvas(const QString& id, const QString& section)
{
    if (!selectSession(id))
        return;
    if (m_canvasModel)
        m_canvasModel->open(id, section);
    auto action = act(QLatin1StringView("canvas"), id);
    action.insert(QStringLiteral("showsCanvas"), showsSomething(id));
    step(action);
}
void DesktopStateModel::hideCanvas()
{
    step(act(QLatin1StringView("hideCanvas")));
}
void DesktopStateModel::closeCanvas()
{
    if (m_canvasModel && !m_canvas.isEmpty())
        m_canvasModel->closeCanvas(m_canvas);
    hideCanvas();
}
bool DesktopStateModel::showsSomething(const QString& id) const
{
    return m_canvasModel && m_canvasModel->showsSomething(id);
}
QJsonObject DesktopStateModel::origin(const QString& id) const
{
    const auto session = m_sessions ? m_sessions->session(id) : std::nullopt;
    return { { QStringLiteral("owner"), session ? session->ownerUserId : QString {} },
        { QStringLiteral("host"), session ? session->hostDeviceId : QString {} } };
}
QJsonObject DesktopStateModel::showing(const QString& id) const
{
    auto action = act(QLatin1StringView("show"), id);
    action.insert(QStringLiteral("origin"), origin(id));
    action.insert(QStringLiteral("showsCanvas"), showsSomething(id));
    return action;
}
QJsonArray DesktopStateModel::step(const QJsonObject& action)
{
    const auto reply = stepped(m_stage, action);
    const auto next = reply[QStringLiteral("stage")].toObject();
    if (next.isEmpty())
        return {};
    m_kept = action[QStringLiteral("type")].toString() == QLatin1StringView("keepShown");
    const auto effects = reply[QStringLiteral("effects")].toArray();
    save(reply[QStringLiteral("saved")].toObject());
    show(next);
    if (m_canvasModel) {
        for (const auto& closed : named(effects, QLatin1StringView("canvasClosed")))
            m_canvasModel->closeCanvas(closed);
    }
    return effects;
}
void DesktopStateModel::show(const QJsonObject& next)
{
    const auto layout = next[QStringLiteral("layout")].toString();
    if (layout != m_stage[QStringLiteral("layout")].toString()) {
        m_settings->setValue(QStringLiteral("window/stageLayout"),
            layout == QStringLiteral("grid") ? QStringLiteral("grid") : QStringLiteral("focus"));
    }
    m_stage = next;
    const auto staged = next[QStringLiteral("staged")].toVariant().toStringList();
    const auto selected = next[QStringLiteral("selected")].toString();
    const auto canvas = next[QStringLiteral("canvas")].toString();
    const auto pins = next[QStringLiteral("pins")].toVariant().toStringList();
    const auto mode = layout == QStringLiteral("grid") && next[QStringLiteral("focused")].isNull() ? Grid : Focus;
    const bool stagedChanged = std::exchange(m_staged, staged) != staged;
    const bool selectedChanged = std::exchange(m_selected, selected) != selected;
    const bool canvasMoved = std::exchange(m_canvas, canvas) != canvas;
    const bool wideEnded = canvas.isEmpty() && std::exchange(m_canvasWide, false);
    const bool modeChanged = std::exchange(m_mode, mode) != mode;
    const bool pinsChanged = std::exchange(m_pins, pins) != pins;
    if (canvasMoved || wideEnded)
        emit canvasChanged();
    if (stagedChanged)
        emit stagedSessionIdsChanged();
    if (selectedChanged)
        emit selectedSessionIdChanged();
    if (modeChanged)
        emit stageLayoutModeChanged();
    if (pinsChanged)
        emit pinnedSessionIdsChanged();
}
void DesktopStateModel::save(const QJsonObject& saved)
{
    const auto before = std::exchange(m_saved, saved);
    if (m_account.isEmpty())
        return;
    const auto changed = [&](QLatin1StringView field) { return saved[field] != before[field]; };
    if (changed(QLatin1StringView("terminals")))
        m_settings->setValue(QStringLiteral("stage/") + m_account, saved[QStringLiteral("terminals")].toVariant().toStringList());
    if (changed(QLatin1StringView("pins")))
        m_settings->setValue(QStringLiteral("pins/") + m_account, saved[QStringLiteral("pins")].toVariant().toStringList());
    if (!changed(QLatin1StringView("selected")))
        return;
    if (const auto selected = saved[QStringLiteral("selected")].toString(); selected.isEmpty())
        m_settings->remove(QStringLiteral("selected/") + m_account);
    else
        m_settings->setValue(QStringLiteral("selected/") + m_account, selected);
}
void DesktopStateModel::setCanvasWide(bool value)
{
    if (m_canvasWide == value || (value && m_canvas.isEmpty()))
        return;
    m_canvasWide = value;
    emit canvasChanged();
}
void DesktopStateModel::setCanvasWidth(qreal value)
{
    if (qFuzzyCompare(m_canvasWidth, value))
        return;
    m_canvasWidth = value;
    emit canvasChanged();
}
bool DesktopStateModel::unstageSession(const QString& id)
{
    if (!m_staged.contains(id))
        return false;
    step(act(QLatin1StringView("dismiss"), id));
    return true;
}
void DesktopStateModel::setStageLayoutMode(StageLayoutMode mode)
{
    auto action = act(QLatin1StringView("layout"));
    action.insert(QStringLiteral("layout"), mode == Grid ? QStringLiteral("grid") : QStringLiteral("single"));
    step(action);
}
void DesktopStateModel::toggleFocusForSelectedSession()
{
    if (!m_selected.isEmpty())
        step(act(QLatin1StringView("focus"), m_selected));
}
void DesktopStateModel::setModalVisible(QObject* modal, bool visible)
{
    if (!modal) return;
    const bool wasOpen = modalOpen();
    if (visible && !m_modals.contains(modal)) {
        m_modals.insert(modal, connect(modal, &QObject::destroyed, this,
            [this, modal] { setModalVisible(modal, false); }));
    } else if (!visible) {
        disconnect(m_modals.take(modal));
    }
    if (wasOpen != modalOpen()) emit modalOpenChanged();
}
void DesktopStateModel::dismissDialogs()
{
    if (modalOpen())
        emit dialogsDismissed();
}
void DesktopStateModel::clearError()
{
    if (!m_error.isEmpty()) {
        m_error.clear();
        emit lastErrorChanged();
    }
}
void DesktopStateModel::noteOutside(const QString& id)
{
    if (m_notedOutside.contains(id))
        return;
    m_notedOutside.append(id);
    emit notedOutsideChanged();
}
void DesktopStateModel::dismissNote(const QString& id, const QString& note)
{
    if (m_dismissedNotes.value(id).toString() == note)
        return;
    m_dismissedNotes.insert(id, note);
    emit dismissedNotesChanged();
}
void DesktopStateModel::switchAccount(const QString& userId)
{
    const auto account = userId.isEmpty() ? QStringLiteral("local")
                                          : QString::fromLatin1(userId.toUtf8().toBase64(
                                                QByteArray::Base64UrlEncoding | QByteArray::OmitTrailingEquals));
    const auto selected = m_settings->value(QStringLiteral("selected/") + account).toString();
    m_account.clear();
    step({ { QStringLiteral("type"), QStringLiteral("account") },
        { QStringLiteral("terminals"),
            QJsonArray::fromStringList(m_settings->value(QStringLiteral("stage/") + account).toStringList()) },
        { QStringLiteral("selected"), selected.isEmpty() ? QJsonValue() : QJsonValue(selected) },
        { QStringLiteral("pins"),
            QJsonArray::fromStringList(m_settings->value(QStringLiteral("pins/") + account).toStringList()) } });
    m_account = account;
    m_notedOutside.clear();
    emit notedOutsideChanged();
    m_dismissedNotes.clear();
    emit dismissedNotesChanged();
}
void DesktopStateModel::noteClosing(const QString& id)
{
    step(act(QLatin1StringView("closing"), id));
}
void DesktopStateModel::cancelClosing(const QString& id)
{
    step(act(QLatin1StringView("notClosing"), id));
}
void DesktopStateModel::togglePin(const QString& id)
{
    auto action = act(QLatin1StringView("pin"), id);
    action.insert(QStringLiteral("origin"), origin(id));
    step(action);
}
void DesktopStateModel::arrangePins(const QStringList& ids)
{
    step({ { QStringLiteral("type"), QStringLiteral("arrangePins") }, { QStringLiteral("ids"), QJsonArray::fromStringList(ids) } });
}
bool DesktopStateModel::moveStaged(const QString& id, const QString& target)
{
    if (id == target || !m_staged.contains(id) || !m_staged.contains(target))
        return false;
    auto action = act(QLatin1StringView("move"), id);
    action.insert(QStringLiteral("target"), target);
    step(action);
    return true;
}
void DesktopStateModel::setLauncherPrompt(const QString& value)
{
    if (m_launcherPrompt == value)
        return;
    m_launcherPrompt = value;
    emit launcherDraftChanged();
}
void DesktopStateModel::setLauncherFolder(const QString& value)
{
    if (m_launcherFolder == value)
        return;
    m_launcherFolder = value;
    emit launcherDraftChanged();
}
void DesktopStateModel::setLauncherRemoteFolder(const QString& computer, const QString& path)
{
    if (m_launcherRemoteFolders.value(computer).toString() == path)
        return;
    m_launcherRemoteFolders.insert(computer, path);
    emit launcherDraftChanged();
}
void DesktopStateModel::clearLauncherDraft()
{
    if (m_launcherPrompt.isEmpty() && m_launcherFolder.isEmpty() && m_launcherRemoteFolders.isEmpty())
        return;
    m_launcherPrompt.clear();
    m_launcherFolder.clear();
    m_launcherRemoteFolders.clear();
    emit launcherDraftChanged();
}
void DesktopStateModel::reconcile()
{
    if (!m_sessions || !m_sessions->hasAuthoritativeSnapshot())
        return;
    QJsonArray listed;
    for (const auto& session : m_sessions->all()) {
        listed.append(QJsonObject { { QStringLiteral("id"), session.id },
            { QStringLiteral("owner"), session.ownerUserId }, { QStringLiteral("host"), session.hostDeviceId },
            { QStringLiteral("local"), session.kind == QStringLiteral("local") },
            { QStringLiteral("hidden"), session.hidden },
            { QStringLiteral("restoredFrom"),
                session.restoredFrom.isEmpty() ? QJsonValue() : QJsonValue(session.restoredFrom) },
            { QStringLiteral("showsCanvas"), showsSomething(session.id) } });
    }
    auto arrived = named(step({ { QStringLiteral("type"), QStringLiteral("sessions") },
                             { QStringLiteral("sessions"), listed } }),
        QLatin1StringView("arrived"));
    if (m_notedOutside.removeIf([this](const QString& id) { return !m_sessions->containsSession(id); }) > 0)
        emit notedOutsideChanged();
    if (m_dismissedNotes.removeIf([this](QVariantMap::iterator note) { return !m_sessions->containsSession(note.key()); }) > 0)
        emit dismissedNotesChanged();
    arrived.removeIf([this](const QString& id) { return !m_staged.contains(id); });
    if (!arrived.isEmpty())
        emit restored(arrived);
}
void DesktopStateModel::attachWindow(QWindow* window, std::optional<QSize> overrideSize)
{
    if (m_window) {
        m_window->removeEventFilter(this);
        disconnect(m_window, &QWindow::activeChanged, this, &DesktopStateModel::watchingChanged);
        disconnect(m_window, &QWindow::visibilityChanged, this, &DesktopStateModel::onScreenChanged);
    }
    m_window = window;
    emit watchingChanged();
    emit onScreenChanged();
    if (!window)
        return;
    connect(window, &QWindow::activeChanged, this, &DesktopStateModel::watchingChanged);
    connect(window, &QWindow::visibilityChanged, this, &DesktopStateModel::onScreenChanged);
    const auto* screen = window->screen() ? window->screen() : QGuiApplication::primaryScreen();
    const QRect available = screen ? screen->availableGeometry() : QRect(0, 0, 1280, 820);
    window->setMinimumSize(QSize(std::min(820, available.width()), std::min(560, available.height())));
    QRect geometry = m_settings
                         ->value(QStringLiteral("window/geometry"),
                             QRect(available.topLeft() + QPoint(40, 40), QSize(1280, 820)))
                         .toRect();
    if (overrideSize)
        geometry.setSize(*overrideSize);
    geometry.setSize(geometry.size().boundedTo(available.size()).expandedTo(window->minimumSize()));
    geometry.moveLeft(
        std::clamp(geometry.left(), available.left(), available.right() - geometry.width() + 1));
    geometry.moveTop(std::clamp(geometry.top(), available.top(), available.bottom() - geometry.height() + 1));
    window->setGeometry(geometry);
    window->installEventFilter(this);
    if (!overrideSize && m_settings->value(QStringLiteral("window/maximized"), false).toBool())
        window->setWindowState(Qt::WindowMaximized);
}
bool DesktopStateModel::watching() const
{
    return m_window && m_window->isActive();
}
bool DesktopStateModel::onScreen() const
{
    return m_window && m_window->visibility() != QWindow::Hidden && m_window->visibility() != QWindow::Minimized;
}
void DesktopStateModel::bringToFront(const QString& activationToken)
{
    if (!m_window)
        return;
    if (m_window->windowStates() & Qt::WindowMinimized)
        m_window->setWindowStates(m_window->windowStates() & ~Qt::WindowMinimized);
    m_window->setVisible(true);
    withActivationToken(activationToken, [this] {
        m_window->raise();
        m_window->requestActivate();
    });
}
void DesktopStateModel::askForAttention()
{
    if (!m_window)
        return;
    m_window->setVisible(true);
    m_window->alert(0);
}
void DesktopStateModel::answerShowRequest()
{
    if (QGuiApplication::applicationState() == Qt::ApplicationActive)
        bringToFront();
    else
        askForAttention();
}
void DesktopStateModel::saveWindow()
{
    m_windowSave.stop();
    if (!std::exchange(m_windowUnsaved, false))
        return;
    m_settings->setValue(QStringLiteral("window/maximized"), m_windowMaximized);
    if (m_windowGeometry.isValid())
        m_settings->setValue(QStringLiteral("window/geometry"), m_windowGeometry);
    m_settings->sync();
    if (m_settings->status() != QSettings::NoError) {
        m_error = tr("Kodosi could not save the window preferences.");
        emit lastErrorChanged();
    }
}
void DesktopStateModel::keepShown()
{
    if (!m_kept)
        step(act(QLatin1StringView("keepShown")));
}
bool DesktopStateModel::eventFilter(QObject* object, QEvent* event)
{
    const auto type = event->type();
    if (object == m_window && type == QEvent::KeyPress)
        keepShown();
    if (object == m_window
        && (type == QEvent::Move || type == QEvent::Resize || type == QEvent::WindowStateChange
            || type == QEvent::Close)) {
        m_windowMaximized = m_window->windowState() == Qt::WindowMaximized;
        if (m_window->windowState() == Qt::WindowNoState)
            m_windowGeometry = m_window->geometry();
        m_windowUnsaved = true;
        if (type == QEvent::Close)
            saveWindow();
        else
            m_windowSave.start();
    }
    return QObject::eventFilter(object, event);
}
}
