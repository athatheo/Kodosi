import Kodosi 1.0
import QtQuick
import QtWebChannel
import Kodosi.Models 1.0 as Models

/// The page of Notes, and what the app does for it.
EditorWebView {
    id: root

    property bool up: false
    property bool attached: false
    final property bool ready: false
    final property double notebook: 0
    /// The person has the page before them, and its notebook is still the open one.
    readonly property bool current: up && ready && notebook === Models.Notes.notebook

    hostScript: `
        new QWebChannel(qt.webChannelTransport, ({ objects: { page, app } }) => {
          // The app has one dialog, and reads the files after it closed. So the next one waits until they are here.
          let answer;
          let last = Promise.resolve();
          const pick = (markdown, most) => (last = last.then(() => new Promise((resolve) => { answer = resolve; page.pick(markdown, most); })));
          const host = window.notesView.hosted(
            {
              theme: app.look, language: app.language, dates: page.dates, scale: app.scale,
              ready: () => page.ready(), copy: (text) => page.copy(text),
              openChat: (session) => new Promise((resolve) => page.openChat(session ?? "", resolve)),
              reportSketch: () => page.reportSketch(),
              newSession: () => page.newSession(),
              pickFile: (most) => pick(false, most),
              importMarkdown: (most) => pick(true, most),
              saveFile: (file) => page.save(file.name, file.data),
              showFile: (path) => new Promise((resolve) => page.show(path, resolve)),
              openUrl: (url) => page.open(url),
            },
            (frame) => page.sent(frame),
          );
          page.picked.connect((files) => answer?.(JSON.parse(files)));
          page.received.connect(host.deliver);
          page.raised.connect(host.show);
          page.lowered.connect(host.hide);
          page.reopened.connect(host.reopen);
          app.lookChanged.connect(() => host.restyle(app.look));
          app.scaleChanged.connect(() => host.rescale(app.scale));
          app.finishing.connect(() => host.save().then(() => app.finished()));
          page.started();
        });`

    entryPoint: "kodosi-notes://view/index.html"

    Later {
        id: reportSheet
        sourceComponent: ReportDialog {}
    }

    /// Shows the chat of a session, or of Dosi without one. It says whether there is such a chat.
    function openChat(id: string): bool {
        if (id.length === 0) {
            if (Models.Dosi.on)
                Models.Dosi.openConversation();
            return Models.Dosi.on;
        }
        const session = Identity.session(id);
        if (!session)
            return false;
        return session.projectId ? Models.SessionOpener.activateInProject(id, session.projectId) : Models.SessionOpener.activate(id);
    }

    Component.onCompleted: root.notebook = Models.Notes.notebook
    onUpChanged: {
        if (!root.up)
            reportSheet.active = false;
        if (!root.attached)
            return;
        if (root.up)
            bridge.raised();
        else
            bridge.lowered();
    }
    onRendererLost: {
        root.attached = false;
        root.ready = false;
    }

    pageBridge: QtObject {
        id: bridge

        readonly property string dates: Qt.locale().name.replace("_", "-")

        signal received(string frame)
        signal raised()
        signal lowered()
        signal reopened()
        signal picked(string files)

        function sent(frame: string): void {
            Models.Notes.send(root.notebook, frame);
        }
        function ready(): void {
            root.ready = true;
        }
        function copy(text: string): void {
            Models.DesktopFiles.copyText(text);
        }
        function openChat(session: string): bool {
            const opened = root.current && root.openChat(session);
            if (opened)
                Models.Windows.bringToFront();
            return opened;
        }
        function reportSketch(): void {
            if (!root.current || Models.Windows.modalOpen)
                return;
            (reportSheet.made() as ReportDialog).ask({ kind: "sketch" }, "", "");
        }
        function newSession(): void {
            if (!root.current)
                return;
            Models.Windows.bringToFront();
            if (!Models.Windows.modalOpen)
                Ask.launcher("");
        }
        function pick(markdown: bool, most: int): void {
            if (!Models.DesktopFiles.requestNoteFiles(markdown, most))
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
        function onFilesRead(files: string) {
            bridge.picked(files);
        }

        target: Models.Notes
    }
    Spinner {
        anchors.centerIn: parent
        size: 18
        visible: !root.ready
    }
}
