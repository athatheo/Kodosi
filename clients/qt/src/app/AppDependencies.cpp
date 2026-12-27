#include "app/AppDependencies.hpp"
#include "app/QmlModelTypes.hpp"
#include "canvas/CanvasImages.hpp"
#include "presentation/chat/ChatImages.hpp"
#include "terminal/TerminalView.hpp"

#include <QCoreApplication>
#include <QGuiApplication>
#include <QNetworkInformation>
#include <QTimer>
#include <QWindow>

#include <utility>
#ifdef Q_OS_WIN
#include "platform/windows/WindowFrame.hpp"
#include <QQuickWindow>
#endif

using namespace Qt::StringLiterals;

namespace kodosi {

namespace {

/// Does it now and after every change.
template <typename Sender, typename Signal, typename Apply>
void follow(const Sender& sender, Signal changed, const QObject& context, Apply apply)
{
    apply();
    QObject::connect(&sender, changed, &context, apply);
}

/// Qt collects garbage in slices. An item that it creates between two slices can lose its properties, and stays empty.
/// Only a new engine reads this, and the programs that the app starts must not get it.
std::unique_ptr<QQmlApplicationEngine> engineWithWholeCollection()
{
    const bool collectsWhole = !qEnvironmentVariableIsSet("QV4_GC_TIMELIMIT") && qputenv("QV4_GC_TIMELIMIT", "0");
    auto engine = std::make_unique<QQmlApplicationEngine>();
    if (collectsWhole)
        qunsetenv("QV4_GC_TIMELIMIT");
    return engine;
}

#ifdef Q_OS_WIN
WindowFrame* frame(QWindow& window)
{
    auto* frame = new WindowFrame(window);
    if (auto* quick = qobject_cast<QQuickWindow*>(&window)) {
        frame->setColor(quick->color());
        QObject::connect(quick, &QQuickWindow::colorChanged, frame, &WindowFrame::setColor);
    }
    return frame;
}
#endif

}

AppDependencies::AppDependencies(const Preferences& preferences, DesktopSettings& settings, const QString& executable)
    : m_settings(settings)
    , m_windowSettings(preferences())
    , m_shortcuts(preferences())
    , m_engine(engineWithWholeCollection())
#ifdef Q_OS_LINUX
    , m_update(executable)
#endif
{
    followSettings();
    followStage();
    followPresence();
    followRuntime();
    joinFiles();
    joinDesktop();
    followUpdate(executable);
    provideViews();
}

void AppDependencies::followSettings()
{
    follow(m_appearance, &AppearanceModel::changed, m_workspace, [this] { m_workspace.setTerminalLook(m_appearance.terminalLook()); });
    follow(m_shortcuts, &ShortcutsModel::keysChanged, *this, [this] { TerminalView::setAppKeys(m_shortcuts.taken()); });
    follow(m_settings, &DesktopSettings::changed, m_notifications, [this] {
        m_canvas.setCodeEnabled(m_settings.showsCode() && m_canvasWeb.available());
        m_notifications.setNotifies(m_settings.notifies());
        m_lifecycle.setUpdatesAutomatically(m_settings.updatesAutomatically());
    });
}

void AppDependencies::followStage()
{
    follow(m_stage, &StageModel::changed, m_tiling, [this] { m_tiling.setStage(m_stage.staged(), m_stage.front(), m_stage.mode()); });
    m_workspace.sessionActions().setStartSize([this] {
        const auto* window = QGuiApplication::focusWindow();
        return TerminalView::startSize(
            m_tiling.nextTerminalSize(), m_settings.terminal(), window ? window->devicePixelRatio() : qGuiApp->devicePixelRatio());
    });
}

void AppDependencies::followPresence()
{
    m_lifecycle.setQuietRestartCheck([this] { return m_presence.quietForRestart(); });
    m_presence.setActive(QGuiApplication::applicationState() == Qt::ApplicationActive);
    connect(qGuiApp, &QGuiApplication::applicationStateChanged, &m_presence, [this](Qt::ApplicationState state) {
        m_presence.setActive(state == Qt::ApplicationActive);
        if (state == Qt::ApplicationActive)
            m_launcher.lookAgain();
    });

    if (QNetworkInformation::loadDefaultBackend()) {
        // The link and its transport can change together. As on the phones, let the new route settle.
        auto* network = QNetworkInformation::instance();
        auto* settled = new QTimer(this);
        settled->setSingleShot(true);
        settled->setInterval(std::chrono::seconds(1));
        const auto changed = [settled] { settled->start(); };
        connect(network, &QNetworkInformation::reachabilityChanged, settled, changed);
        connect(network, &QNetworkInformation::transportMediumChanged, settled, changed);
        connect(network, &QNetworkInformation::isBehindCaptivePortalChanged, settled, changed);
        connect(settled, &QTimer::timeout, this, [this] {
            if (m_runtime.isRunning())
                (void)m_runtime.send("app.network"_L1);
        });
    }
}

void AppDependencies::followRuntime()
{
    connect(&m_runtime, &RuntimeBridge::runningChanged, this, [this](bool running) {
        if (!running) {
            m_presence.disconnected();
            m_notes.reset();
        }
    });
    // The workspace has let the account go by now, so nothing shows what these hold of it.
    connect(&m_runtime, &CommandSink::accountChanged, this, [this] {
        m_canvas.reset();
        m_canvasFiles.reset();
        m_chats.reset();
        m_pipes.closeAll();
        m_history.reset();
        m_providerFiles.reset();
        m_launcher.reset();
    });
    connect(&m_workspace, &Workspace::hostReady, this, [this](int awaySeconds) {
        m_presence.connected(awaySeconds);
        m_pipes.renewPipes();
        m_chats.reopenWatched();
        emit m_notes.lost();
        m_launcher.lookAgain();
    });
}

void AppDependencies::joinFiles()
{
    connect(&m_files, &DesktopFileIntegration::failed, &m_runtime, qOverload<const QString&>(&CommandSink::report));
    connect(&m_links, &Links::failed, &m_runtime, qOverload<const QString&>(&CommandSink::report));
    connect(&m_files, &DesktopFileIntegration::filesPicked, &m_workspace, &Workspace::addFiles);
    connect(&m_files, &DesktopFileIntegration::dosiFilesPicked, &m_workspace.dosi(), &DosiModel::addPicked);
    connect(&m_files, &DesktopFileIntegration::noteFilesPicked, &m_notes, &Notes::read);
    connect(&m_workspace.account(), &AccountModel::signInPageReady, &m_files, &DesktopFileIntegration::openWebUrl);
    connect(&m_canvasFiles, &CanvasFiles::copyReady, &m_files, &DesktopFileIntegration::saveCopy);
    connect(&m_chats, &SessionChats::copyReady, &m_files, &DesktopFileIntegration::saveCopy);
}

void AppDependencies::joinDesktop()
{
    const auto offerInTray = [this] { m_tray.offer(m_notes.offered(), m_canvas.controlling()); };
    follow(m_notes, &Notes::notebookChanged, m_tray, offerInTray);
    follow(m_canvas, &CanvasModel::desktopChanged, m_tray, offerInTray);
    connect(&m_tray, &DesktopTray::openRequested, this, [this] { m_windows.bringToFront(); });
    connect(&m_tray, &DesktopTray::stopControlRequested, &m_canvas, &CanvasModel::stopControl);
    connect(&m_notifications, &SessionNotifications::sessionRequested, &m_workspace.opener(), &SessionOpener::openNotified);
    connect(&m_workspace.account(), &AccountModel::browserAnswered, this, [this] { m_windows.bringToFront(); });
}

void AppDependencies::followUpdate([[maybe_unused]] const QString& executable)
{
#ifdef Q_OS_LINUX
    m_lifecycle.setUpdateCheck([executable] { return PackageUpdate::ready(executable); });
    connect(&m_update, &PackageUpdate::availabilityChanged, &m_lifecycle, &ApplicationLifecycleModel::setUpdateInstalled);
#else
    connect(&m_update, &PackageUpdate::staged, &m_lifecycle, [this] { m_lifecycle.setUpdateInstalled(true); });
#endif
}

void AppDependencies::provideViews()
{
    [this](auto&... models) { (qml::provide(*m_engine, models), ...); }(m_workspace, m_workspace.account(),
        m_workspace.people(), m_workspace.devices(), m_workspace.projects(), m_workspace.dosi(), m_workspace.opener(),
        m_workspace.sessionActions(), m_workspace.sharing(), m_history, m_providerFiles, m_launcher, m_appearance, m_settings, m_windows,
        m_stage, m_workbench, m_sessions, m_tiling, m_files, m_lifecycle, m_surfaces, m_tray, m_links, m_canvas, m_canvasFiles, m_pipes,
        m_notes, m_canvasWeb, m_shortcuts, m_chats, m_prose, m_browserSettings, m_screenSharing);
    auto* chatImages = new ChatImages(m_chats);
    m_engine->addImageProvider(u"canvas"_s, new CanvasImages(m_canvasFiles));
    m_engine->addImageProvider(u"chat"_s, chatImages);
    connect(&m_runtime, &CommandSink::accountChanged, m_engine.get(), [chatImages] { chatImages->clear(); });
    connect(m_engine.get(), &QQmlApplicationEngine::objectCreationFailed, qApp, [] { QCoreApplication::exit(EXIT_FAILURE); },
        Qt::QueuedConnection);
}

bool AppDependencies::open(std::optional<QSize> size, bool minimized)
{
    m_lifecycle.start();
    m_engine->loadFromModule(u"Kodosi"_s, u"Main"_s);
    if (m_engine->rootObjects().isEmpty())
        return false;
    auto* window = qobject_cast<QWindow*>(m_engine->rootObjects().first());
    auto* notes = window ? window->findChild<QWindow*>(u"window.notes"_s) : nullptr;
    if (!notes)
        return false;
#ifdef Q_OS_WIN
    frame(*window);
    auto* notesFrame = frame(*notes);
    follow(m_windows, &AppWindows::notesOnTopChanged, *notesFrame, [this, notesFrame] { notesFrame->setOnTop(m_windows.notesOnTop()); });
#endif
    m_files.setTransientParent(window);
    m_windows.attachMain(window, size);
    m_windows.attachNotes(notes);
    m_files.setNotesWindow(notes);
    if (minimized)
        window->showMinimized();
    return true;
}

void AppDependencies::activate(const AppActivation& activation)
{
    if (!activation.sessionId.isEmpty())
        return m_workspace.opener().openNotified(activation.sessionId, activation.token);
    m_windows.bringToFront(activation.token);
    if (!activation.appVersion.isEmpty())
        m_lifecycle.offerRestart(activation.appVersion, QCoreApplication::applicationVersion());
}

}
