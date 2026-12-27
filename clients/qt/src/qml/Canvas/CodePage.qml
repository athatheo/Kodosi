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
    readonly property real textScale: KodosiTheme.textScale
    readonly property double stamp: target?.at ?? 0
    property double delivered: 0
    // Base64 length of an 8 MiB frame.
    readonly property int frameLimit: 4 * Math.ceil((8 * 1024 * 1024) / 3)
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
    onTextScaleChanged: if (started && live) bridge.rescale(textScale)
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
              page.launch.connect((theme, scale, language, state, target) => {
                const limit = 8 * 1024 * 1024;
                let latest = target?.at ?? 0;
                let pending = false, sequence = 0;
                const recover = (root, id = "", discard = false) => new Promise((resolve, reject) => {
                  const tag = ++sequence;
                  const finish = (number, ok, result) => {
                    if (number !== tag) return;
                    clearTimeout(timeout);
                    page.recovered.disconnect(finish);
                    if (ok) resolve(result ? JSON.parse(result) : null);
                    else reject(Error("changed"));
                  };
                  const timeout = setTimeout(() => finish(tag, false), 10000);
                  page.recovered.connect(finish);
                  page.recover(tag, root, id, discard);
                });
                const host = window.codeView.hosted({
                  theme, scale, language, target: target ?? undefined,
                  lastDraft: state.draft, lastRoute: state.route, recover, claim: recover,
                  ready: () => page.ready(),
                  draft: value => {
                    // A very large paste can still be undone in the editor.
                    if (value == null || value.text.length <= limit) page.keep(value ?? {});
                  },
                  pending: value => { pending = !!value; page.waiting(value ?? null); },
                  visited: route => page.visited(route, pending ? 0 : latest),
                  preview: text => page.preview(text.slice(0, limit)),
                  copy: text => page.copy(text),
                }, frame => page.sent(frame));
                page.received.connect(frame => host.deliver(frame));
                page.attached.connect(() => host.attach());
                page.detached.connect(() => host.detach());
                page.restyle.connect(theme => host.restyle(theme));
                page.rescale.connect(scale => host.rescale(scale));
                page.present.connect((target, force) => { latest = target.at; host.show(target, force); });
                page.ping.connect(() => { if (host.ping()) page.alive(); });
                page.started();
              });
              page.boot();
            });`, WebEngineScript.MainWorld);
    }

    QtObject {
        id: bridge

        WebChannel.id: "page"

        signal launch(var theme, real scale, string language, var state, var target)
        signal recovered(int tag, bool ok, string json)
        signal attached()
        signal detached()
        signal received(string frame)
        signal restyle(var theme)
        signal rescale(real scale)
        signal present(var target, bool force)
        signal ping()

        function boot(): void {
            if (!root.live || root.started)
                return;
            const run = root.run;
            Models.Canvas.restoreCode(root.sessionId, run, ok => {
                if (!root || !root.live || root.started)
                    return;
                if (!ok || run !== root.run) {
                    root.fail();
                    return;
                }
                const saved = Models.Canvas.codeState(root.sessionId);
                const seen = saved.acceptedAt ?? 0;
                root.delivered = Math.max(seen, root.stamp);
                bridge.launch(root.theme, root.textScale, Models.DesktopSettings.currentLanguage, saved, root.stamp > seen ? root.target : null);
            });
        }
        function recover(tag: int, folder: string, claim: string, discard: bool): void {
            if (!root.live)
                return;
            Models.Canvas.recoverCode(root.sessionId, root.run, folder, claim, discard, (ok, result) => {
                if (root && root.live)
                    bridge.recovered(tag, ok, result);
            });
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
        function keep(value: var): void {
            if (root.live && !Models.Canvas.keepCodeDraft(root.sessionId, root.run, value))
                root.fail();
        }
        function visited(route: var, acceptedAt: double): void {
            if (root.live)
                Models.Canvas.visitedCode(root.sessionId, root.run, route, acceptedAt);
        }
        function waiting(value: var): void {
            if (root.live)
                root.pending(value);
        }
        function preview(text: string): void {
            if (root.live)
                root.preview(text.slice(0, 8 * 1024 * 1024));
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
