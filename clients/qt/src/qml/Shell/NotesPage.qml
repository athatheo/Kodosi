import Kodosi 1.0
import QtQuick
import QtWebChannel
import QtWebEngine
import Kodosi.Models 1.0 as Models

WebEngineView {
    id: root

    property bool up: false
    property bool attached: false
    final property bool ready: false
    // The notebook that was open when the page started. The runtime drops what the page sends to another.
    final property double notebook: 0

    readonly property string host: `
        new QWebChannel(qt.webChannelTransport, ({ objects: { page } }) => {
          const host = window.notesView.hosted(
            {
              theme: page.look, language: page.language, scale: page.scale,
              ready: () => page.ready(), copy: (text) => page.copy(text),
            },
            (frame) => page.sent(frame),
          );
          page.received.connect(host.deliver);
          page.raised.connect(host.show);
          page.lowered.connect(host.hide);
          page.reopened.connect(host.reopen);
          page.lookChanged.connect(() => host.restyle(page.look));
          page.scaleChanged.connect(() => host.rescale(page.scale));
          page.started();
        });`

    url: "kodosi-notes://view/index.html"
    profile: Models.CanvasWeb.viewProfile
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

    Component.onCompleted: root.notebook = Models.Notes.notebook
    onUpChanged: {
        if (!root.attached)
            return;
        if (root.up)
            bridge.raised();
        else
            bridge.lowered();
    }
    onLoadingChanged: info => {
        if (info.status === WebEngineLoadingInfo.LoadSucceededStatus)
            runJavaScript(root.host, WebEngineScript.MainWorld);
    }
    onNavigationRequested: request => {
        if (request.url.toString() !== root.url.toString())
            request.reject();
    }
    onRenderProcessTerminated: {
        root.attached = false;
        root.ready = false;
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

        readonly property string language: Models.DesktopSettings.currentLanguage
        readonly property real scale: KodosiTheme.textScale
        readonly property var look: KodosiTheme.viewLook

        signal received(string frame)
        signal raised()
        signal lowered()
        signal reopened()

        function sent(frame: string): void {
            Models.Notes.send(root.notebook, frame);
        }
        function ready(): void {
            root.ready = true;
        }
        function copy(text: string): void {
            Models.DesktopFiles.copyText(text);
        }
        function started(): void {
            root.attached = true;
            if (root.up)
                bridge.raised();
        }

        WebChannel.id: "page"
    }
    Connections {
        function onReceived(frame: string) {
            bridge.received(frame);
        }
        function onLost() {
            if (root.attached && root.up)
                bridge.reopened();
        }

        target: Models.Notes
    }
    Spinner {
        anchors.centerIn: parent
        size: 18
        visible: !root.ready
    }
}
