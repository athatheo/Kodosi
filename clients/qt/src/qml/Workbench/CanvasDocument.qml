import Kodosi 1.0
import QtQuick
import QtWebChannel
import QtWebEngine
import Kodosi.Models 1.0 as Models

// Sandboxed WebEngine view for bundled document views; communicates only via the document pipe.
WebEngineView {
    id: root

    required property string sessionId
    required property string key
    required property string view
    property string pipe: ""
    property bool shown: false

    readonly property string host: `
        new QWebChannel(qt.webChannelTransport, ({ objects: { page } }) => {
          const host = window.documentHost = window.documentView.hosted(
            { kind: page.view, theme: page.look, preferences: page.preferences, language: page.language, ready: () => page.ready() },
            (frame) => page.sent(frame),
          );
          page.received.connect(host.deliver);
          page.attached.connect(host.attach);
          page.detached.connect(host.detach);
          page.lookChanged.connect(() => host.restyle(page.look));
          page.preferencesChanged.connect(() => host.prefer(page.preferences));
          page.started();
        });`

    function selection(done: var): void {
        runJavaScript("window.documentHost ? window.documentHost.selection() : ''", WebEngineScript.MainWorld,
            words => done(typeof words === "string" ? words : ""));
    }
    function join(): void {
        root.pipe = Models.CanvasDocuments.open(root.sessionId, root.key);
    }

    url: "kodosi-document://view/index.html"
    profile: Models.CanvasWeb.viewProfile
    backgroundColor: KodosiTheme.surface
    webChannel: channel
    userScripts.collection: [{
        name: "channel",
        sourceUrl: "qrc:///qtwebchannel/qwebchannel.js",
        injectionPoint: WebEngineScript.DocumentCreation,
        worldId: WebEngineScript.MainWorld
    }]
    settings.javascriptCanOpenWindows: false
    settings.localContentCanAccessFileUrls: false
    settings.localContentCanAccessRemoteUrls: false
    settings.errorPageEnabled: false
    settings.focusOnNavigationEnabled: false
    settings.navigateOnDropEnabled: false
    settings.screenCaptureEnabled: false
    settings.webRTCPublicInterfacesOnly: true

    Component.onDestruction: Models.CanvasDocuments.close(root.pipe)
    onLoadingChanged: info => {
        if (info.status === WebEngineLoadingInfo.LoadSucceededStatus)
            runJavaScript(root.host, WebEngineScript.MainWorld);
    }
    onNavigationRequested: request => {
        if (request.url.toString() === root.url.toString())
            return;
        request.reject();
        if (request.navigationType === WebEngineNavigationRequest.LinkClickedNavigation && request.userInitiated)
            Models.Canvas.follow(root.sessionId, request.url);
    }
    onNewWindowRequested: request => {
        if (request.userInitiated)
            Models.Canvas.follow(root.sessionId, request.requestedUrl);
    }
    onRenderProcessTerminated: {
        root.shown = false;
        Models.CanvasDocuments.close(root.pipe);
        root.pipe = "";
        root.reload();
    }
    onContextMenuRequested: request => request.accepted = true
    onJavaScriptConsoleMessage: () => {}
    onPermissionRequested: permission => permission.deny()
    onFileDialogRequested: request => {
        request.accepted = true;
        request.dialogReject();
    }
    onJavaScriptDialogRequested: request => {
        request.accepted = true;
        request.dialogReject();
    }
    onColorDialogRequested: request => {
        request.accepted = true;
        request.dialogReject();
    }

    WebChannel {
        id: channel

        registeredObjects: [bridge]
    }
    QtObject {
        id: bridge

        readonly property string view: root.view
        readonly property string language: Models.DesktopSettings.currentLanguage
        readonly property var preferences: Models.DesktopSettings.viewPreferences[root.view] || ({})
        readonly property var look: KodosiTheme.viewLook

        signal received(string frame)
        signal attached()
        signal detached()

        function sent(frame: string): void {
            Models.CanvasDocuments.send(root.pipe, frame);
        }
        function ready(): void {
            root.shown = true;
        }
        function started(): void {
            root.join();
        }

        WebChannel.id: "page"
    }
    Connections {
        function onOpened(pipe: string) {
            if (pipe === root.pipe)
                bridge.attached();
        }
        function onReceived(pipe: string, frame: string) {
            if (pipe === root.pipe)
                bridge.received(frame);
        }
        function onLost(pipe: string) {
            if (pipe === root.pipe)
                bridge.detached();
        }
        function onClosed(pipe: string) {
            if (pipe === root.pipe) {
                root.pipe = "";
                bridge.detached();
            }
        }

        target: Models.CanvasDocuments
    }
    Spinner {
        anchors.centerIn: parent
        size: 18
        visible: !root.shown
    }
}
