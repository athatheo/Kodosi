#include "app/AppActivation.hpp"
#include "app/AppLanguage.hpp"
#include "app/ApplicationLifecycleModel.hpp"
#include "app/DeepLinkRouter.hpp"
#include "app/QmlModelTypes.hpp"
#include "canvas/CanvasImages.hpp"
#include "canvas/CanvasWeb.hpp"
#include "logging/QtLogForwarder.hpp"
#include "platform/Presence.hpp"
#include "platform/SessionNotifications.hpp"
#include "runtime/RuntimeBridge.hpp"
#include "presentation/AppearanceModel.hpp"
#include "presentation/CanvasDocuments.hpp"
#include "presentation/ChatImages.hpp"
#include "presentation/ChatProse.hpp"
#include "presentation/SessionChat.hpp"
#include "presentation/CanvasModel.hpp"
#include "presentation/ConversationHistoryModel.hpp"
#include "presentation/DesktopSettings.hpp"
#include "presentation/DesktopStateModel.hpp"
#include "presentation/Notes.hpp"
#include "presentation/ProviderFilesModel.hpp"
#include "presentation/SessionCatalogModel.hpp"
#include "presentation/ShortcutsModel.hpp"
#include "presentation/SessionTilingLayoutModel.hpp"
#include "presentation/Workspace.hpp"
#include "platform/DesktopFileIntegration.hpp"
#include "platform/DesktopTray.hpp"
#include "platform/System.hpp"
#include "terminal/TerminalAccessibility.hpp"
#include "terminal/TerminalSessionRegistry.hpp"
#include "terminal/TerminalSurfaceController.hpp"
#include "terminal/TerminalView.hpp"
#include <kodosi_runtime.h>
#include <QApplication>
#include <QDateTime>
#include <QFontDatabase>
#include <QProcess>
#include <QQmlApplicationEngine>
#include <QRegularExpression>
#include <QSettings>
#include <QSystemTrayIcon>
#include <QWindow>
#include <memory>
#include <optional>
#include <utility>
#ifdef Q_OS_LINUX
#include <QFile>
#include <QFileSystemWatcher>
#include <sys/stat.h>
#endif
#ifdef Q_OS_WIN
#include "platform/windows/PackageUpdate.hpp"
#include "platform/windows/WindowFrame.hpp"
#include <QFont>
#include <QQuickWindow>
#endif

namespace {

class AppClaim final {
public:
    AppClaim() = default;
    AppClaim(const AppClaim&) = delete;
    AppClaim& operator=(const AppClaim&) = delete;
    ~AppClaim() { release(); }

    void release()
    {
        if (!std::exchange(m_released, true))
            kodosi_close_app();
    }

private:
    bool m_released = false;
};

QString loadFont(const QString& path)
{
    const auto families = QFontDatabase::applicationFontFamilies(QFontDatabase::addApplicationFont(path));
    if (families.isEmpty())
        qWarning().noquote() << "The app could not load the font" << path;
    return families.value(0);
}

QString startFailure()
{
    kodosi_start_failure_t failure {};
    return kodosi_last_start_failure(&failure) == 1 ? QString::fromUtf8(failure.message)
                                                    : QCoreApplication::translate("main", "Kodosi could not start.");
}

}

int main(int argc, char* argv[])
{
#ifdef Q_OS_LINUX
    if (!qEnvironmentVariableIsSet("QT_QPA_PLATFORMTHEME"))
        qputenv("QT_QPA_PLATFORMTHEME", "xdgdesktopportal");
    // Qt WebEngine draws the web view of a second window, as Notes is, black on X11 unless the windows share their OpenGL contexts.
    QCoreApplication::setAttribute(Qt::AA_ShareOpenGLContexts);
#endif
#ifdef Q_OS_WIN
    if (!qEnvironmentVariableIsSet("QT_QPA_PLATFORM"))
        qputenv("QT_QPA_PLATFORM", "windows:altgr");
#endif
    kodosi::CanvasWeb::registerScheme();
    QApplication app(argc, argv);
    // Terminals choose their icon fallback font once, so Kodosi NF Mono loads before the first terminal.
    for (const auto* style : { "Regular", "Bold", "Italic", "BoldItalic" })
        loadFont(QStringLiteral(":/kodosi/fonts/KodosiNFMono-%1.ttf").arg(QLatin1StringView(style)));
#ifdef Q_OS_WIN
    QFont::insertSubstitutions(
        QStringLiteral("monospace"),
        {QStringLiteral("Cascadia Mono"), QStringLiteral("Consolas")});
#endif
    app.setQuitOnLastWindowClosed(false);
    QCoreApplication::setOrganizationName(QStringLiteral("Kodosi"));
    QCoreApplication::setOrganizationDomain(QStringLiteral("kodosi.com"));
    QCoreApplication::setApplicationName(QStringLiteral("Kodosi"));
    QCoreApplication::setApplicationVersion(QStringLiteral(KODOSI_VERSION));
    kodosi::AppLanguage::install(
        app, kodosi::AppLanguage::resolved(QSettings().value(QStringLiteral("app/language")).toString()));
    kodosi_set_language(kodosi::AppLanguage::current().toUtf8().constData());
    const auto executable = QCoreApplication::applicationFilePath();
#ifdef Q_OS_LINUX
    QGuiApplication::setDesktopFileName(QStringLiteral("com.kodosi.Kodosi"));
#endif
    std::optional<QSize> windowSize;
    kodosi::AppActivation launch { .route = {}, .token = kodosi::takeActivationToken(), .appVersion = {} };
    const auto arguments = app.arguments();
    for (int i = 1; i < arguments.size(); ++i) {
        if (arguments[i] == QStringLiteral("--window-size")) {
            if (i + 1 >= arguments.size())
                return EXIT_FAILURE;
            const auto match
                = QRegularExpression(QStringLiteral("^([0-9]+)x([0-9]+)$")).match(arguments[++i]);
            if (!match.hasMatch() || match.captured(1).toInt() < 820 || match.captured(2).toInt() < 560)
                return EXIT_FAILURE;
            windowSize = QSize(match.captured(1).toInt(), match.captured(2).toInt());
        } else if (!arguments[i].startsWith(QLatin1Char('-'))) {
            if (launch.route)
                return EXIT_FAILURE;
            launch.route = kodosi::DeepLinkRouter::parse(arguments[i]);
        }
    }

    kodosi::AppActivations activations;
    AppClaim claim;
    const char* preferences = nullptr;
    auto role = kodosi_prepare(&kodosi::AppActivations::receive, &activations, &preferences);
    if (role == KODOSI_APP_SECONDARY) {
        const auto json = launch.toJson();
        role = kodosi_forward_activation(
            reinterpret_cast<const uint8_t*>(json.constData()), static_cast<uintptr_t>(json.size()));
        if (role == KODOSI_APP_FORWARDED)
            return EXIT_SUCCESS;
    }
    if (role != KODOSI_APP_OWNER) {
        qCritical().noquote() << startFailure();
        return EXIT_FAILURE;
    }
    const kodosi::QtLogForwarder logs;
    const auto preferencesPath = preferences ? QString::fromUtf8(preferences) : QString();
    const auto settings = [&preferencesPath] {
        if (preferencesPath.isEmpty())
            return std::make_unique<QSettings>();
        auto isolated = std::make_unique<QSettings>(preferencesPath, QSettings::IniFormat);
        isolated->setFallbacksEnabled(false);
        return isolated;
    };
    const auto quietly = [&settings] {
        const auto store = settings();
        const auto restarted = store->value(QStringLiteral("app/reopensQuietly")).toLongLong();
        store->remove(QStringLiteral("app/reopensQuietly"));
        return restarted > 0 && qAbs(QDateTime::currentSecsSinceEpoch() - restarted) < 120;
    }();
    kodosi::AppLanguage::install(
        app, kodosi::AppLanguage::resolved(settings()->value(QStringLiteral("app/language")).toString()));
    kodosi_set_language(kodosi::AppLanguage::current().toUtf8().constData());
    kodosi::TerminalSessionRegistry terminalSessions;
    kodosi::RuntimeBridge runtime(terminalSessions);
    kodosi::ApplicationLifecycleModel lifecycle(runtime);
    kodosi::SessionCatalogModel sessions;
    kodosi::DesktopStateModel desktop(settings());
    desktop.attachSessionCatalog(&sessions);
    kodosi::DesktopSettings desktopSettings(settings(), QSystemTrayIcon::isSystemTrayAvailable());
    kodosi::Workspace workspace(runtime, sessions, desktop, desktopSettings);
    kodosi::CanvasModel canvas(runtime, sessions);
    workspace.attachCanvas(canvas);
    desktop.attachCanvas(&canvas);
    kodosi::CanvasDocuments documents(runtime, runtime, sessions);
    kodosi::Notes notes(runtime);
    kodosi::SessionChats chats(documents, sessions);
    kodosi::ChatProse prose;
    kodosi::CanvasWeb canvasWeb(canvas);
    kodosi::ConversationHistoryModel history(runtime);
    kodosi::ProviderFilesModel providerFiles(runtime);
    kodosi::AgentLauncherModel launcher(runtime);
    kodosi::AppearanceModel appearance(settings());
    QString kodosiFamily;
    const QStringList weights { QStringLiteral("Regular"), QStringLiteral("Medium"), QStringLiteral("SemiBold"),
        QStringLiteral("Bold"), QStringLiteral("Heavy") };
    for (const auto& weight : weights) {
        const auto family = loadFont(QStringLiteral(":/kodosi/fonts/KodosiNF-%1.otf").arg(weight));
        if (kodosiFamily.isEmpty())
            kodosiFamily = family;
        if (weight == weights.last())
            appearance.setInitialsFamily(family);
    }
    const auto systemFont = QGuiApplication::font();
    appearance.setFontFamilies(systemFont.family(), kodosiFamily);
    const auto applyAppFont = [&appearance, systemFont] {
        auto font = systemFont;
        font.setFamily(appearance.fontFamily());
        QGuiApplication::setFont(font);
    };
    applyAppFont();
    QObject::connect(&appearance, &kodosi::AppearanceModel::appFontChanged, &appearance, applyAppFont);
    workspace.setTerminalLook(appearance.terminalLook());
    QObject::connect(&appearance, &kodosi::AppearanceModel::terminalLookChanged, &workspace,
        [&] { workspace.setTerminalLook(appearance.terminalLook()); });
    kodosi::ShortcutsModel shortcuts(settings());
    kodosi::TerminalView::setAppKeys(shortcuts.taken());
    QObject::connect(&shortcuts, &kodosi::ShortcutsModel::keysChanged, &shortcuts,
        [&] { kodosi::TerminalView::setAppKeys(shortcuts.taken()); });
    kodosi::DesktopFileIntegration files;
    kodosi::SessionTilingLayoutModel tiling;
    const auto followStage = [&] {
        tiling.setStagedSessionIds(desktop.stagedSessionIds());
        tiling.setSelectedSessionId(desktop.selectedSessionId());
        tiling.setLayoutMode(desktop.stageLayoutMode());
    };
    for (const auto signal : { &kodosi::DesktopStateModel::stagedSessionIdsChanged,
             &kodosi::DesktopStateModel::selectedSessionIdChanged, &kodosi::DesktopStateModel::stageLayoutModeChanged })
        QObject::connect(&desktop, signal, &tiling, followStage);
    followStage();
    workspace.sessionActions().setStartSize([&] {
        const auto* window = QGuiApplication::focusWindow();
        return kodosi::TerminalView::startSize(tiling.nextTerminalSize(), desktopSettings.fontFamily(),
            desktopSettings.fontSize(), desktopSettings.lineHeight(),
            window != nullptr ? window->devicePixelRatio() : qApp->devicePixelRatio());
    });
    kodosi::SystemNotificationDriver notifications;
    kodosi::SessionNotifications sessionNotifications(sessions, notifications);
    sessionNotifications.setNotifies(desktopSettings.notifies());
    QObject::connect(&desktopSettings, &kodosi::DesktopSettings::settingsChanged, &sessionNotifications,
        [&] { sessionNotifications.setNotifies(desktopSettings.notifies()); });
    lifecycle.setUpdatesAutomatically(desktopSettings.updatesAutomatically());
    QObject::connect(&desktopSettings, &kodosi::DesktopSettings::settingsChanged, &lifecycle,
        [&] { lifecycle.setUpdatesAutomatically(desktopSettings.updatesAutomatically()); });
    kodosi::SystemPresenceSource presenceSource;
    kodosi::PresenceReporter presence(runtime, presenceSource);
    presence.setActive(QGuiApplication::applicationState() == Qt::ApplicationActive);
    QObject::connect(&app, &QGuiApplication::applicationStateChanged, &presence,
        [&](Qt::ApplicationState state) { presence.setActive(state == Qt::ApplicationActive); });
    kodosi::TerminalSurfaceController surfaces(terminalSessions, runtime, sessions);
    kodosi::DesktopTray tray(desktopSettings);
    kodosi::installTerminalAccessibility();

    QObject::connect(&runtime, &kodosi::RuntimeBridge::eventReceived, &app, [&](const QJsonObject& event, quint64 accountEpoch, const QByteArray& payload) {
        const auto type = event.value(QStringLiteral("type")).toString();
        if (type.startsWith(QStringLiteral("notes."))) {
            notes.apply(event);
            return;
        }
        presence.apply(event);
        workspace.apply(event, accountEpoch);
        sessionNotifications.apply(event);
        if (type == QStringLiteral("system.restart"))
            lifecycle.applyRestart(event.value(QStringLiteral("quiet")).toBool(), event.value(QStringLiteral("stops")).toInt());
        if (type == QStringLiteral("canvas.result") || type == QStringLiteral("canvas.error"))
            canvas.apply(event);
        if (type.startsWith(QStringLiteral("document.")))
            documents.apply(event);
        if (type == QStringLiteral("chat.result") || type == QStringLiteral("chat.error"))
            chats.apply(event);
        if (type.startsWith(QStringLiteral("browser.")))
            canvas.applyBrowser(event);
        if (type.startsWith(QStringLiteral("screen.")))
            canvas.applyScreen(event);
        if (type == QStringLiteral("provider.result") || type == QStringLiteral("provider.error")) {
            history.apply(event, payload);
            providerFiles.apply(event);
            launcher.apply(event);
        }
        if (type == QStringLiteral("folders.result") || type == QStringLiteral("folders.error"))
            launcher.apply(event);
        if (type == QStringLiteral("auth.ready") || type == QStringLiteral("auth.required")) {
            history.reset();
            providerFiles.reset();
        }
    });
    QObject::connect(&runtime, &kodosi::RuntimeBridge::fellBehind, &app, [&](const QString& message) {
        workspace.abandonPending(message);
        canvas.abandonPending(message);
        documents.renewPipes();
        chats.abandonPending(message);
        notes.renew();
        history.abandonPending(message);
        providerFiles.abandonPending(message);
        launcher.abandonPending(message);
    });
    QObject::connect(&runtime, &kodosi::RuntimeBridge::runningChanged, &app, [&](bool running) {
        if (!running) {
            workspace.reset();
            canvas.reset();
            documents.closeAll();
            notes.reset();
            chats.abandonPending({});
            chats.forgetClosed();
            history.reset();
            providerFiles.reset();
            launcher.reset();
        }
    });
    QObject::connect(&workspace, &kodosi::Workspace::accountDataCleared, &app, [&] {
        canvas.reset();
        documents.closeAll();
        chats.abandonPending({});
        chats.forgetClosed();
        history.reset();
        providerFiles.reset();
        launcher.reset();
    });
    QObject::connect(&workspace, &kodosi::Workspace::hostReady, &launcher, [&] {
        launcher.refresh(true);
        launcher.resumeWatching();
    });
    QObject::connect(&files, &kodosi::DesktopFileIntegration::filesPicked, &workspace, &kodosi::Workspace::addFiles);
    QObject::connect(&files, &kodosi::DesktopFileIntegration::dosiFilesPicked, &workspace.dosi(), &kodosi::DosiModel::addFiles);
    QObject::connect(&files, &kodosi::DesktopFileIntegration::pageFilesPicked, &canvas, &kodosi::CanvasModel::giveFiles);
    QObject::connect(&files, &kodosi::DesktopFileIntegration::noteFilesPicked, &notes, &kodosi::Notes::read);
    QObject::connect(&canvas, &kodosi::CanvasModel::copyReady, &files, &kodosi::DesktopFileIntegration::saveCopy);
    QObject::connect(&chats, &kodosi::SessionChats::copyReady, &files, &kodosi::DesktopFileIntegration::saveCopy);
    QObject::connect(&canvas, &kodosi::CanvasModel::problem, &workspace, &kodosi::Workspace::setError);
    QQmlApplicationEngine engine;
    kodosi::qml::provideModels(engine, workspace, history, providerFiles, launcher, appearance, desktopSettings,
        desktop, sessions, tiling, files, lifecycle, surfaces, tray, canvas, documents, notes, canvasWeb, shortcuts, chats,
        prose);
    auto* chatImages = new kodosi::ChatImages(chats);
    engine.addImageProvider(QStringLiteral("canvas"), new kodosi::CanvasImages(canvas));
    engine.addImageProvider(QStringLiteral("chat"), chatImages);
    QObject::connect(&workspace, &kodosi::Workspace::accountDataCleared, &engine, [chatImages] { chatImages->clear(); });
    QObject::connect(&runtime, &kodosi::RuntimeBridge::runningChanged, &engine, [chatImages](bool running) {
        if (!running)
            chatImages->clear();
    });
    QObject::connect(
        &engine, &QQmlApplicationEngine::objectCreationFailed, &app,
        [] { QCoreApplication::exit(EXIT_FAILURE); }, Qt::QueuedConnection);
    lifecycle.beginInitialStart();
    engine.loadFromModule(QStringLiteral("Kodosi"), QStringLiteral("Main"));
    if (engine.rootObjects().isEmpty())
        return EXIT_FAILURE;
    auto* window = qobject_cast<QWindow*>(engine.rootObjects().first());
    auto* notesWindow = window ? window->findChild<QWindow*>(QStringLiteral("window.notes")) : nullptr;
    if (!notesWindow)
        return EXIT_FAILURE;
#ifdef Q_OS_WIN
    const auto frame = [](QWindow* framed) {
        auto* frame = new kodosi::WindowFrame(*framed);
        if (auto* quick = qobject_cast<QQuickWindow*>(framed)) {
            frame->setColor(quick->color());
            QObject::connect(quick, &QQuickWindow::colorChanged, frame, &kodosi::WindowFrame::setColor);
        }
        return frame;
    };
    frame(window);
    auto* notesFrame = frame(notesWindow);
    notesFrame->setOnTop(desktop.notesOnTop());
    QObject::connect(&desktop, &kodosi::DesktopStateModel::notesOnTopChanged, notesFrame,
        [notesFrame, &desktop] { notesFrame->setOnTop(desktop.notesOnTop()); });
#endif
    files.setTransientParent(window);
    desktop.attachWindow(window, windowSize);
    desktop.attachNotesWindow(notesWindow);
    files.setNotesWindow(notesWindow);
    if (quietly)
        window->showMinimized();
    const auto open = [&](const kodosi::AppActivation& activation) {
        const auto destination = activation.route ? activation.route->destination : std::nullopt;
        if (destination && destination->notification) {
            workspace.sessionActions().openNotified(destination->sessionId, activation.token);
            return;
        }
        desktop.bringToFront(activation.token);
        if (!activation.appVersion.isEmpty())
            lifecycle.offerRestart(activation.appVersion, QStringLiteral(KODOSI_VERSION));
        if (!activation.route)
            return;
        if (destination)
            workspace.route(*destination);
        else
            workspace.setError(kodosi::DeepLinkRouter::userMessage(activation.route->error));
    };
    QObject::connect(&sessionNotifications, &kodosi::SessionNotifications::sessionRequested, &app,
        [&](const QString& id, const QString& token) { workspace.sessionActions().openNotified(id, token); });
    QObject::connect(&workspace, &kodosi::Workspace::showRequested, &app, [&](const QString& id) {
        if (workspace.sessionActions().activate(id))
            desktop.answerShowRequest();
    });
    QObject::connect(&tray, &kodosi::DesktopTray::openRequested, &app, [&] { desktop.bringToFront(); });
#ifdef Q_OS_LINUX
    const auto program = QFile::encodeName(executable);
    struct stat running {};
    ::stat(program.constData(), &running);
    QFileSystemWatcher update { QStringList { executable } };
    QObject::connect(&update, &QFileSystemWatcher::fileChanged, &lifecycle, [&lifecycle, program, running] {
        struct stat installed {};
        if (::stat(program.constData(), &installed) != 0 || installed.st_ino != running.st_ino)
            lifecycle.setUpdateInstalled();
    });
#endif
#ifdef Q_OS_WIN
    kodosi::PackageUpdate update;
    QObject::connect(&update, &kodosi::PackageUpdate::staged, &lifecycle,
        &kodosi::ApplicationLifecycleModel::setUpdateInstalled);
#endif
    if (!quietly)
        open(launch);
    activations.setHandler(open);
    QObject::connect(&app, &QCoreApplication::aboutToQuit, &lifecycle, [&] { lifecycle.stop(); });
    const auto code = app.exec();
    if (lifecycle.restartRequested()) {
        claim.release();
        if (lifecycle.restartsQuietly())
            settings()->setValue(QStringLiteral("app/reopensQuietly"), QDateTime::currentSecsSinceEpoch());
#ifdef Q_OS_WIN
        if (kodosi::PackageUpdate::openAgainAfterExit())
            return code;
#endif
        QProcess::startDetached(executable, {});
    }
    return code;
}
