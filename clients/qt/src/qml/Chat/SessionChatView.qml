import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

FocusScope {
    id: root

    signal focused
    signal terminalRequested
    signal canvasItemRequested(string key)
    signal linkQuestionRequested(url link, string target)
    signal linkRefused(string target, string reason)

    required property string sessionId
    required property var session
    required property Look look
    property string otherComputer: ""
    property Models.SessionChat watched: null
    readonly property Models.SessionChat chat: Models.Chats.chat(sessionId)
    readonly property string agent: Models.DesktopSettings.agentLabel(session.program || "")
    readonly property string writer: chat.facts.agent || session.program || ""
    readonly property var shownFiles: ((session.canvas || {}).items || []).map(item => item.key)

    function focusComposer(): void {
        dock.focusComposer()
    }
    function follow(): void {
        if (watched === chat)
            return
        if (watched)
            watched.unwatch()
        watched = chat
        if (watched)
            watched.watch()
    }
    function open(link: string): void {
        const terminal = Mentions.terminal(link)
        const shown = terminal.length > 0 ? "" : Models.Canvas.shownAt(root.sessionId, link)
        if (terminal.length > 0)
            Models.SessionActions.activate(terminal)
        else if (shown.length > 0)
            root.canvasItemRequested(shown)
        else
            root.chat.follow(link, root.otherComputer)
    }
    function peer(terminal: string): var {
        return Mentions.peerTargets(root.chat.peers).find(target => target.id === terminal) || null
    }

    objectName: "chat." + sessionId
    Accessible.role: Accessible.Pane
    Accessible.name: qsTr("Chat")

    onActiveFocusChanged: {
        if (activeFocus)
            focused()
    }
    onChatChanged: {
        follow()
        chat.showFiles(shownFiles)
    }
    onShownFilesChanged: chat.showFiles(shownFiles)
    Component.onCompleted: {
        follow()
        chat.showFiles(shownFiles)
    }
    Component.onDestruction: {
        if (watched)
            watched.unwatch()
    }

    Connections {
        function onLinkQuestionRequested(link: url, target: string) {
            root.linkQuestionRequested(link, target)
        }
        function onLinkRefused(target: string, reason: string) {
            root.linkRefused(target, reason)
        }

        target: root.chat
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        ChatThread {
            id: thread

            Layout.fillWidth: true
            Layout.fillHeight: true
            chat: root.chat
            session: root.session
            look: root.look
            agent: Models.DesktopSettings.agentLabel(root.writer)
            program: root.writer

            onTapped: root.focused()
            onLinkActivated: link => root.open(link)
            onPictureOpened: name => viewer.show(name)
        }
        ChatDock {
            id: dock

            Layout.fillWidth: true
            Layout.maximumHeight: root.height
            chat: root.chat
            session: root.session
            sessionId: root.sessionId
            look: root.look
            agent: root.agent
            room: root.height
            onSent: thread.toEnd(true)
            onTerminalRequested: root.terminalRequested()
            onLinkActivated: link => root.open(link)
            onPictureOpened: name => viewer.show(name)
        }
    }
    DropArea {
        id: pictureDrop

        anchors.fill: parent
        anchors.margins: 6
        enabled: root.chat.canWrite
        keys: ["text/uri-list"]
        objectName: root.objectName + ".pictures"

        onDropped: drop => {
            drop.accept(Qt.CopyAction)
            root.chat.addPictures(drop.urls)
            dock.focusComposer()
        }

        DropSlot {
            anchors.fill: parent
            shown: pictureDrop.containsDrag
            radius: KodosiTheme.radiusLg
        }
    }
    SessionDropArea {
        id: chatDrop

        anchors.fill: parent
        anchors.margins: 6
        radius: KodosiTheme.radiusLg
        enabled: root.chat.canWrite && root.chat.peers.length > 0
        objectName: root.objectName + ".drop"

        onEntered: drag => drag.accepted = root.peer(drag.getDataAsString("application/x-kodosi-session")) !== null
        onSessionDropped: (id, at) => {
            dropMenu.target = root.peer(id)
            if (dropMenu.target)
                Qt.callLater(() => dropMenu.popup(chatDrop, at.x, at.y))
        }
    }
    ChatPictureViewer {
        id: viewer

        chat: root.chat
        look: root.look
    }
    ChatPeerMenu {
        id: dropMenu

        titled: true
        identifier: "chat.drop"
        onMentionChosen: target => dock.mention(target)
        onHandOffChosen: target => {
            root.chat.handOff(target.id)
            thread.toEnd(true)
        }
    }
}
