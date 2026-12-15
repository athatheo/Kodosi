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
    final property double notebook: 0
    signal newSessionRequested
    readonly property var targets: {
        const list = [];
        if (Models.Dosi.state !== "unavailable" && Models.Dosi.state !== "off")
            list.push({ id: "dosi", name: "Dosi", subtitle: Models.Dosi.line, kind: "dosi",
                state: Models.Dosi.state === "working" ? "working" : "idle" });
        for (const session of Models.Sessions.listedSessions) {
            const id = root.target(session);
            if (id.length === 0)
                continue;
            const where = [Models.DesktopSettings.agentLabel(session.program), session.hostLabel].filter(part => part.length > 0);
            list.push({ id: id, name: session.name, subtitle: where.join(" · "), kind: "session",
                state: session.working ? "working" : session.asks ? "waiting" : session.sign === "done" ? "done" : "idle" });
        }
        return list;
    }

    readonly property string host: `
        new QWebChannel(qt.webChannelTransport, ({ objects: { page } }) => {
          const sends = new Map();
          let asked = 0;
          let picked;
          let imported;
          const host = window.notesView.hosted(
            {
              theme: page.look, language: page.language, scale: page.scale, targets: JSON.parse(page.targets),
              ready: () => page.ready(), copy: (text) => page.copy(text),
              newSession: () => page.newSession(),
              send: (target, payload) => new Promise((resolve) => {
                if (payload.ink !== undefined && (payload.immediate !== false || !payload.ink))
                  return resolve(false);
                const request = String(++asked);
                sends.set(request, resolve);
                page.send(request, target, payload.text, payload.immediate === true, payload.ink ?? "");
              }),
              pickFile: () => new Promise((resolve) => { picked = resolve; page.pick(false); }),
              importMarkdown: () => new Promise((resolve) => { imported = resolve; page.pick(true); }),
              saveFile: (file) => page.save(file.name, file.data),
              showFile: (path) => new Promise((resolve) => page.show(path, resolve)),
              openUrl: (url) => page.open(url),
            },
            (frame) => page.sent(frame),
          );
          page.sendAnswered.connect((request, sent) => { sends.get(request)?.(sent); sends.delete(request); });
          page.picked.connect((files) => { picked?.(JSON.parse(files)); picked = undefined; });
          page.imported.connect((notes) => { imported?.(JSON.parse(notes)); imported = undefined; });
          page.targetsChanged.connect(() => host.setTargets(JSON.parse(page.targets)));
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

    function target(session: var): string {
        const program = session.program || "";
        return session.canControl && session.isOwner && !session.dosi && session.shownFace === "chat"
            && (session.face || "").length > 0 && Models.DesktopSettings.agentOf(program) !== "shell"
            ? `chat:${session.id}:${session.incarnationId}:${program}` : "";
    }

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
        readonly property string targets: JSON.stringify(root.targets)

        signal received(string frame)
        signal raised()
        signal lowered()
        signal reopened()
        signal sendAnswered(string request, bool sent)
        signal picked(string files)
        signal imported(string notes)

        function sent(frame: string): void {
            Models.Notes.send(root.notebook, frame);
        }
        function ready(): void {
            root.ready = true;
        }
        function copy(text: string): void {
            Models.DesktopFiles.copyText(text);
        }
        function newSession(): void {
            if (root.up && root.ready && root.notebook === Models.Notes.notebook)
                root.newSessionRequested();
        }
        function send(request: string, target: string, text: string, now: bool, ink: string): void {
            const words = text.trim();
            if (!root.up || !root.ready || root.notebook !== Models.Notes.notebook || !target || !words.length || (now && ink.length)) {
                bridge.sendAnswered(request, false);
                return;
            }
            if (target === "dosi") {
                const there = root.targets.some(entry => entry.id === target) && (!ink.length || Models.Dosi.addInk(ink));
                if (there && now) {
                    Models.Dosi.send(words);
                } else if (there) {
                    Models.Dosi.ask(words);
                    Models.DesktopState.bringToFront();
                }
                bridge.sendAnswered(request, there);
                return;
            }
            const session = Models.Sessions.listedSessions.find(entry => root.target(entry) === target);
            if (!session) {
                bridge.sendAnswered(request, false);
                return;
            }
            if (now) {
                Models.Chats.sendAlone(request, session.id, session.incarnationId, session.program, words);
                return;
            }
            const projectId = session.projectId || "";
            if (projectId.length > 0) {
                if (!Models.SessionActions.activateInProject(session.id)) {
                    bridge.sendAnswered(request, false);
                    return;
                }
                Models.Projects.open(projectId);
                Models.DesktopState.activeView = Models.DesktopState.Projects;
            } else {
                if (!Models.DesktopState.selectSession(session.id)) {
                    bridge.sendAnswered(request, false);
                    return;
                }
                Models.DesktopState.activeView = Models.DesktopState.Sessions;
            }
            const chat = Models.Chats.chat(session.id);
            if (ink.length && !chat.addInk(ink)) {
                bridge.sendAnswered(request, false);
                return;
            }
            chat.write(words);
            Models.DesktopState.bringToFront();
            bridge.sendAnswered(request, true);
        }
        function pick(markdown: bool): void {
            if (Models.DesktopFiles.requestNoteFiles(markdown))
                return;
            if (markdown)
                bridge.imported("[]");
            else
                bridge.picked("[]");
        }
        function save(name: string, data: string): void {
            Models.DesktopFiles.saveEncodedCopy(name, data);
        }
        function show(path: string): bool {
            if (!Models.DesktopFiles.isHere(path))
                return false;
            Models.DesktopFiles.showInFolder(path);
            return true;
        }
        function open(url: string): void {
            if (/^https?:\/\//i.test(url))
                Qt.openUrlExternally(url);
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
        function onFilesRead(markdown: bool, files: string) {
            if (markdown)
                bridge.imported(files);
            else
                bridge.picked(files);
        }

        target: Models.Notes
    }
    Connections {
        function onAloneSent(request: string, sent: bool) {
            bridge.sendAnswered(request, sent);
        }

        target: Models.Chats
    }
    Spinner {
        anchors.centerIn: parent
        size: 18
        visible: !root.ready
    }
}
