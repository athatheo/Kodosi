pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtWebChannel
import QtWebEngine
import Kodosi.Models 1.0 as Models

/// One Code attachment. Its private profile, bridge and session pipe all die with the page.
LocalWebView {
    id: root

    required property string sessionId
    /// The run of the session that it opened for. A later run gets a page of its own.
    required property string run
    required property Look look
    required property var target
    /// Where it lies. Without a place it is out of sight, and stays only until its file has what was typed last.
    property Item place: null
    readonly property string entryPoint: "kodosi-code://view/index.html"
    readonly property var theme: KodosiTheme.pageTheme(look)
    readonly property real textScale: KodosiTheme.textScale
    readonly property bool servers: Models.DesktopSettings.codeServers
    readonly property double stamp: target?.at ?? 0
    property double delivered: 0
    // Base64 length of an 8 MiB frame.
    readonly property int frameLimit: 4 * Math.ceil((8 * 1024 * 1024) / 3)
    property bool live: true
    property bool started: false
    property bool ready: false
    /// The app waits for this page before it ends.
    property bool awaited: false

    signal stopped()
    signal pending(var target)

    function fail(): void {
        if (!live)
            return;
        live = false;
        answered();
        pipe.close();
        settled();
        Qt.callLater(() => {
            if (root)
                root.stopped();
        });
    }
    /// The app hears once that it need not wait for this page, however the page ends.
    function answered(): void {
        if (!awaited)
            return;
        awaited = false;
        --Models.ApplicationLifecycle.writing;
    }
    /// The file has what was typed last, or nothing more comes from the page.
    function settled(): void {
        patience.stop();
        if (!place)
            destroy();
    }

    function present(location: var, force: bool): void {
        if (live && started && location && (force || location.at > delivered)) {
            delivered = location.at;
            bridge.present(location, force);
        }
    }

    parent: place ?? DocumentViews.parking
    anchors.fill: parent

    onStampChanged: present(target, false)
    onPlaceChanged: {
        if (place)
            return;
        if (live && started) {
            patience.start();
            bridge.leaving();
        } else {
            settled();
        }
    }
    onThemeChanged: if (started && live) bridge.restyle(theme)
    onTextScaleChanged: if (started && live) bridge.rescale(textScale)
    onServersChanged: if (started && live) bridge.serve(servers)
    Component.onDestruction: {
        live = false;
        answered();
    }
    Component.onCompleted: {
        const profile = privateProfile.instance();
        if (!Models.CanvasWeb.prepareCode(profile)) {
            fail();
            return;
        }
        root.profile = profile;
        root.url = entryPoint;
    }

    WebEngineProfilePrototype {
        id: privateProfile
    }

    backgroundColor: look.surface
    webChannel: WebChannel {
        registeredObjects: [bridge]
    }
    userScripts.collection: [{
        name: "channel",
        sourceUrl: "qrc:///qtwebchannel/qwebchannel.js",
        injectionPoint: WebEngineScript.DocumentCreation,
        worldId: WebEngineScript.MainWorld
    }]

    onNavigationRequested: request => {
        if (!request.isMainFrame || request.url.toString() !== root.entryPoint || root.started)
            request.reject();
    }
    onRenderProcessTerminated: fail()
    onLoadingChanged: info => {
        if (!root.live || info.url.toString() !== root.entryPoint)
            return;
        if (info.status === WebEngineLoadingInfo.LoadFailedStatus)
            root.fail();
        if (info.status !== WebEngineLoadingInfo.LoadSucceededStatus)
            return;
        runJavaScript(`
            new QWebChannel(qt.webChannelTransport, ({ objects: { page } }) => {
              page.launch.connect((theme, scale, language, servers, state, target) => {
                const host = window.codeView.hosted({
                  theme, scale, language, servers, target: target ?? undefined,
                  lastRoute: state.route,
                  ready: () => page.ready(),
                  pending: value => page.waiting(value ?? null),
                  visited: route => page.visited(route),
                  handled: at => page.handled(at),
                  copy: text => page.copy(text),
                }, frame => page.sent(frame));
                page.received.connect(frame => host.deliver(frame));
                page.attached.connect(() => host.attach());
                page.detached.connect(() => host.detach());
                page.restyle.connect(theme => host.restyle(theme));
                page.rescale.connect(scale => host.rescale(scale));
                page.serve.connect(on => host.serve(on));
                page.present.connect((target, force) => host.show(target, force));
                page.ping.connect(() => { if (host.ping()) page.alive(); });
                page.leaving.connect(() => host.leave().finally(() => page.left()));
                page.finishing.connect(() => host.leave().finally(() => page.finished()));
                page.started();
              });
              page.boot();
            });`, WebEngineScript.MainWorld);
    }

    QtObject {
        id: bridge

        WebChannel.id: "page"

        signal launch(var theme, real scale, string language, bool servers, var state, var target)
        signal attached()
        signal detached()
        signal received(string frame)
        signal restyle(var theme)
        signal rescale(real scale)
        signal serve(bool on)
        signal present(var target, bool force)
        signal ping()
        /// The page writes what was typed last and says `left`.
        signal leaving()
        /// The same before the app ends, answered with `finished`.
        signal finishing()

        function boot(): void {
            if (!root.live || root.started)
                return;
            const saved = Models.Canvas.codeState(root.sessionId);
            const seen = saved.acceptedAt ?? 0;
            root.delivered = Math.max(seen, root.stamp);
            bridge.launch(root.theme, root.textScale, Models.DesktopSettings.currentLanguage, root.servers, saved,
                root.stamp > seen ? root.target : null);
        }
        function left(): void {
            root.settled();
        }
        function finished(): void {
            root.answered();
        }
        function started(): void {
            if (!root.live || root.started)
                return;
            health.missed = 0;
            root.started = true;
            root.present(root.target, false);
            pipe.open();
            if (!pipe.held)
                root.fail();
        }
        function ready(): void {
            health.missed = 0;
            root.ready = true;
        }
        function alive(): void {
            health.missed = 0;
        }
        function sent(frame: string): void {
            if (!root.live || !pipe.held)
                return;
            if (frame.length > root.frameLimit)
                root.fail();
            else
                pipe.send(frame);
        }
        function visited(route: var): void {
            if (root.live)
                Models.Canvas.visitedCode(root.sessionId, root.run, route);
        }
        function handled(at: double): void {
            if (root.live)
                Models.Canvas.handledCode(root.sessionId, root.run, at);
        }
        function waiting(value: var): void {
            if (root.live)
                root.pending(value);
        }
        function copy(text: string): void {
            if (root.live && text.length <= 8 * 1024 * 1024)
                Models.DesktopFiles.copyText(text);
        }
    }

    PagePipe {
        id: pipe

        sessionId: root.sessionId
        key: "code"
        onAttached: if (root.live) bridge.attached()
        onDetached: {
            if (root.live)
                bridge.detached();
            if (!held)
                root.fail();
        }
        onReceived: frame => {
            if (frame.length > root.frameLimit)
                root.fail();
            else if (root.live)
                bridge.received(frame);
        }
    }

    Connections {
        function onFinishing(): void {
            if (!root.live || !root.started || root.awaited)
                return;
            root.awaited = true;
            ++Models.ApplicationLifecycle.writing;
            bridge.finishing();
        }

        target: Models.ApplicationLifecycle
    }
    // A page that never answers goes all the same.
    Timer {
        id: patience

        interval: 2000
        onTriggered: root.settled()
    }

    // One ping at a time. Never charge the page for time the whole app spent asleep.
    Timer {
        id: health

        property int missed: 0
        property double last: 0

        interval: 2500
        repeat: true
        running: root.live && root.visible && KodosiTheme.shown
        onRunningChanged: missed = 0
        onTriggered: {
            const now = Date.now();
            if (now - last > interval * 2)
                missed = 0;
            last = now;
            if (++missed > 4)
                root.fail();
            else if (root.ready && root.started && missed === 1)
                bridge.ping();
        }
    }
}
