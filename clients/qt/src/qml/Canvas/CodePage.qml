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
    required property string run
    required property Look look
    required property var target
    readonly property string entryPoint: "kodosi-code://view/index.html"
    readonly property var theme: KodosiTheme.pageTheme(look)
    readonly property double stamp: target?.at ?? 0
    property double delivered: 0
    property bool live: true
    property bool started: false
    property bool ready: false

    signal stopped()
    signal pending(var target)
    signal preview(string text)

    function fail(): void {
        if (!live)
            return;
        live = false;
        pipe.close();
        Qt.callLater(() => {
            if (root)
                root.stopped();
        });
    }

    function present(location: var, force: bool): void {
        if (live && started && location && (force || location.at > delivered)) {
            delivered = location.at;
            bridge.present(location, force);
        }
    }

    onStampChanged: present(target, false)
    onRunChanged: if (started) fail()
    onThemeChanged: if (started && live) bridge.restyle(theme)
    Component.onDestruction: live = false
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
              page.launch.connect((theme, language, draft, target) => {
                const host = window.codeView.hosted({
                  theme, language, lastDraft: draft ?? undefined, target: target ?? undefined,
                  ready: () => page.ready(),
                  draft: value => page.keep(value ?? {}),
                  pending: value => page.waiting(value ?? null),
                  preview: text => page.preview(text),
                  copy: text => page.copy(text),
                }, frame => page.sent(frame));
                page.received.connect(frame => host.deliver(frame));
                page.attached.connect(() => host.attach());
                page.detached.connect(() => host.detach());
                page.restyle.connect(theme => host.restyle(theme));
                page.present.connect((target, force) => host.show(target, force));
                page.ping.connect(() => { if (host.ping()) page.alive(); });
                page.started();
              });
              page.boot();
            });`, WebEngineScript.MainWorld);
    }

    QtObject {
        id: bridge

        WebChannel.id: "page"

        signal launch(var theme, string language, var draft, var target)
        signal attached()
        signal detached()
        signal received(string frame)
        signal restyle(var theme)
        signal present(var target, bool force)
        signal ping()

        function boot(): void {
            if (!root.live || root.started)
                return;
            const saved = Models.Canvas.codeDraft(root.sessionId);
            root.delivered = root.stamp;
            launch(root.theme, Models.DesktopSettings.currentLanguage, saved.path ? saved : null, root.target);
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
            if (frame.length > 11 * 1024 * 1024)
                root.fail();
            else
                pipe.send(frame);
        }
        function keep(value: var): void {
            if (root.live && !Models.Canvas.keepCodeDraft(root.sessionId, root.run, value))
                root.fail();
        }
        function waiting(value: var): void {
            if (root.live)
                root.pending(value);
        }
        function preview(text: string): void {
            if (root.live)
                root.preview(text.slice(0, 1024 * 1024));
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
            if (frame.length > 11 * 1024 * 1024)
                root.fail();
            else if (root.live)
                bridge.received(frame);
        }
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
