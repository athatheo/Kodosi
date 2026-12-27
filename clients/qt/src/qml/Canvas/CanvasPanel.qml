pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Item {
    id: root

    required property string sessionId
    /// The canvas covers the session.
    property bool wide: false
    /// The stage holds the session beside the canvas, so the session's menu offers the canvas more room.
    property bool widens: false
    property bool chatting: false
    property bool projectEmbedded: false
    property bool zoomedSession: false
    required property var session
    readonly property bool dosi: session.dosi === true
    readonly property Look look: dosi ? KodosiTheme.look : KodosiTheme.lookNamed(session.look)
    readonly property var canvas: session.canvas || null
    readonly property var files: canvas ? canvas.items || [] : []
    readonly property var view: Models.Canvas.views[sessionId] || ({})
    readonly property bool showsCode: view.current === "code" && !dosi && Models.DesktopSettings.showsCode
        && Models.CanvasWeb.available && session.noAccess !== true
    readonly property CanvasCode code: codeLoader.item as CanvasCode
    readonly property string currentKey: canvas || showsCode ? view.current || "" : ""
    readonly property bool emptyFiles: view.emptyFiles === true
    readonly property string section: showsCode ? "code" : currentKey === "browser" || currentKey === "screen" ? currentKey
        : currentKey.length > 0 ? "files" : ""
    readonly property bool shelf: section === "files" && view.shelf === true
    /// What the canvas shows, as long as it is there.
    readonly property string shownKey: {
        if (showsCode || !canvas)
            return "";
        if (section === "files")
            return files.some(item => item.key === currentKey) ? currentKey : "";
        return canvas[section] ? currentKey : "";
    }
    readonly property string agent: dosi ? "Dosi" : Models.Agents.label(session.program)
    readonly property string askTitle: session.canAsk !== true ? "" : qsTr("Ask %1 about this").arg(agent)
    /// What someone asks goes into the chat of the session. Otherwise it goes into its terminal.
    readonly property bool chats: chatting && !!session.face
    /// The one thing that it shows.
    property CanvasItem thing: null
    readonly property bool takesMarks: thing?.takesMarks === true
    property bool revealed: false
    readonly property bool onScreen: visible

    signal widen(bool wide)
    signal hide()
    signal asked()

    /// Asks about a file, with the words that someone selected in it.
    function ask(key: string): void {
        if (thing?.key !== key) {
            askAbout(key, "");
            return;
        }
        thing.selection(words => {
            // The page answers later, and something else can be there by then.
            if (root?.visible && root.shownKey === key)
                root.askAbout(key, words);
        });
    }
    function askAbout(key: string, words: string): void {
        const question = Models.Canvas.question(root.sessionId, key, words);
        if (root.dosi)
            Models.Dosi.ask(question);
        else if (root.chats)
            Models.Chats.chat(root.sessionId).begin(question);
        else if (!Models.SessionActions.input(root.sessionId, question))
            return;
        root.asked();
    }

    function openFileMenu(file: var, source: Item, position: point): void {
        (fileMenu.made() as CanvasFileMenu).openFor(file, source, position);
    }

    onOnScreenChanged: Models.Canvas.watch(sessionId, onScreen)
    Component.onCompleted: revealed = true
    Component.onDestruction: if (onScreen) Models.Canvas.watch(sessionId, false)
    Accessible.role: Accessible.Pane
    Accessible.name: qsTr("Canvas of %1").arg(session.name || qsTr("Session"))

    HoverHandler { id: hover }
    // It lies over an open page too, which would take the file for a link.
    DropArea {
        anchors.fill: parent
        z: 1
        keys: ["text/uri-list"]
        onEntered: drag => drag.accepted = drag.urls.some(url => url.toString().startsWith("file:"))
        onDropped: drop => {
            Models.AppState.addFiles(root.sessionId, drop.urls);
            drop.accept(Qt.CopyAction);
        }
    }
    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        RowLayout {
            Layout.fillWidth: true
            Layout.preferredHeight: 38
            Layout.leftMargin: root.wide ? 7 : 17
            Layout.rightMargin: 6
            spacing: 6

            Item {
                id: lead

                /// What stands beside the parts of the canvas.
                readonly property real taken: (owner.visible ? owner.width + parts.spacing : 0) + (computer.visible ? computer.width + parts.spacing : 0)

                Layout.fillWidth: true
                implicitHeight: 30
                opacity: root.dosi || root.revealed ? 1 : 0

                Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }

                Row {
                    id: parts

                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 8

                    Row {
                        id: owner

                        anchors.verticalCenter: parent.verticalCenter
                        visible: root.wide && !root.dosi
                        spacing: 8

                        AgentMark {
                            anchors.verticalCenter: parent.verticalCenter
                            program: root.session.program || ""
                            size: 20
                            session: root.session
                        }
                        PlainLabel {
                            anchors.verticalCenter: parent.verticalCenter
                            // It gives way to the parts of the canvas.
                            width: Math.min(implicitWidth, 160, Math.max(0, lead.width - KodosiTheme.scaled(200)))
                            text: root.session.name || ""
                            color: root.look.ink
                            font.weight: Font.DemiBold
                        }
                    }
                    CanvasSwitch {
                        anchors.verticalCenter: parent.verticalCenter
                        session: root.session
                        look: root.look
                        chosen: root.emptyFiles ? "files" : root.section
                        named: true
                        room: lead.width - lead.taken
                        pendingCode: root.code?.pending ?? null
                        onPicked: section => {
                            if (section === "code" && root.code?.pending)
                                root.code.accept();
                            else
                                Models.Canvas.show(root.sessionId, section);
                        }
                    }
                    KPicker {
                        id: computer

                        anchors.verticalCenter: parent.verticalCenter
                        visible: root.dosi && values.length > 1
                        Accessible.name: qsTr("Computer")
                        values: root.dosi ? Models.Sessions.dosiCanvases.map(canvas => ({ value: canvas.computerId, label: canvas.hostLabel })) : []
                        current: root.session.computerId || ""
                        onPicked: value => Models.Workbench.dosiCanvasComputer = value
                    }
                }
            }
            KIconButton {
                readonly property bool waits: !active && !!root.thing?.marks.drawn

                glyph: "edit"
                size: 26
                // Marks that are open can always be put away, also without a connection.
                visible: active || root.takesMarks
                active: root.thing?.marks.open === true
                terminalLook: root.look
                focusPolicy: Qt.TabFocus
                Accessible.name: qsTr("Mark up")
                Accessible.description: waits ? qsTr("There are marks on this") : ""
                onClicked: root.thing.marks.press()

                NewDot {
                    x: parent.width - 7
                    y: 1
                    size: 6
                    color: root.look.glowOrange
                    visible: parent.waits
                }
            }
            KIconButton {
                glyph: "canvas"
                size: 26
                terminalLook: root.look
                active: true
                opacity: root.dosi && !hover.hovered ? 0.6 : 1
                Accessible.name: qsTr("Hide canvas")
                onClicked: root.hide()

                Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionHover } }
            }
            Rectangle {
                visible: !root.dosi
                Layout.preferredWidth: 1
                Layout.preferredHeight: 14
                color: KodosiTheme.alpha(root.look.hairline, 0.8)
            }
            SessionKeys {
                visible: !root.dosi
                session: root.session
                sessionId: root.sessionId
                look: root.look
                chatting: root.chatting
                projectEmbedded: root.projectEmbedded
                zoomed: root.zoomedSession
                canvasWidens: root.widens
                canvasWide: root.wide
                onWidenRequested: wide => root.widen(wide)
            }
        }
        Rectangle {
            id: body

            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.topMargin: 3
            Layout.leftMargin: 5
            Layout.rightMargin: 5
            Layout.bottomMargin: 5
            radius: KodosiTheme.radiusSm
            color: KodosiTheme.sheet
            clip: true
            opacity: root.dosi || root.revealed ? 1 : 0

            Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }

            ColumnLayout {
                anchors.fill: parent
                spacing: 0

                CanvasFilesRow {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 32
                    Layout.leftMargin: 6
                    Layout.rightMargin: 6
                    visible: root.section === "files"
                    sessionId: root.sessionId
                    files: root.files
                    currentKey: root.currentKey
                    shelf: root.shelf
                    canControl: root.session.canControl === true
                    onMenuRequested: (file, source, position) => root.openFileMenu(file, source, position)
                }
                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 1
                    visible: root.section === "files"
                    color: KodosiTheme.alpha(KodosiTheme.hairline, 0.6)
                }
                Item {
                    Layout.fillWidth: true
                    Layout.fillHeight: true

                    Loader {
                        id: codeLoader

                        anchors.fill: parent
                        active: root.showsCode
                        sourceComponent: CanvasCode {
                            sessionId: root.sessionId
                            run: root.session.incarnationId || ""
                            look: root.look
                            target: root.canvas?.code ?? null
                            onCloseRequested: root.hide()
                        }
                    }
                    CanvasShelf {
                        anchors.fill: parent
                        visible: root.shelf
                        sessionId: root.sessionId
                        files: root.files
                        onMenuRequested: (file, source, position) => root.openFileMenu(file, source, position)
                    }
                    Repeater {
                        model: root.shownKey.length > 0 ? [root.shownKey] : []
                        onItemAdded: (index, item) => root.thing = item as CanvasItem

                        CanvasItem {
                            required property string modelData

                            anchors.fill: parent
                            visible: !root.shelf
                            sessionId: root.sessionId
                            session: root.session
                            canvas: root.canvas
                            key: modelData
                            askTitle: root.askTitle
                            agent: root.agent
                            onAsked: words => root.askAbout(modelData, words)
                            // Without a chat the words stand in the terminal now, and the person sends them there.
                            onSent: if (!root.dosi && !root.chats) root.asked()
                        }
                    }
                    Spinner {
                        id: opening

                        anchors.centerIn: parent
                        size: 18
                        visible: !root.showsCode && root.shownKey.length === 0 && root.view.opening === true
                    }
                    Column {
                        anchors.centerIn: parent
                        spacing: 10
                        visible: root.dosi && !root.emptyFiles && root.shownKey.length === 0 && !opening.visible

                        DosiFace {
                            anchors.horizontalCenter: parent.horizontalCenter
                            size: 44
                            mood: root.session.canControl === true ? "resting" : "off"
                            still: true
                        }
                        PlainLabel {
                            anchors.horizontalCenter: parent.horizontalCenter
                            text: root.session.canControl === true ? qsTr("The canvas shows nothing.") : root.session.statusLabel || ""
                            color: KodosiTheme.inkMuted
                        }
                    }
                    Column {
                        anchors.centerIn: parent
                        width: Math.min(parent.width - 32, 360)
                        spacing: 14
                        visible: !root.showsCode && (!root.dosi || root.emptyFiles) && root.shownKey.length === 0 && !opening.visible

                        KIcon {
                            anchors.horizontalCenter: parent.horizontalCenter
                            size: 30
                            name: root.emptyFiles ? "stack" : "canvas"
                            color: KodosiTheme.inkFaint
                        }
                        PlainLabel {
                            anchors.horizontalCenter: parent.horizontalCenter
                            text: root.emptyFiles ? qsTr("No files yet") : qsTr("The canvas shows nothing.")
                            color: KodosiTheme.inkMuted
                        }
                        KeyRow {
                            anchors.horizontalCenter: parent.horizontalCenter
                            width: Math.min(implicitWidth, room)
                            visible: root.session.canControl === true
                            room: parent.width

                            KButton {
                                Layout.fillWidth: true
                                compact: true
                                iconName: "doc-add"
                                text: qsTr("Add a file…")
                                onClicked: Models.DesktopFiles.requestFiles(root.sessionId)
                            }
                            KButton {
                                Layout.fillWidth: true
                                visible: !root.emptyFiles
                                compact: true
                                iconName: "browser-a"
                                text: qsTr("Open Browser")
                                onClicked: Models.Canvas.show(root.sessionId, "browser")
                            }
                            KButton {
                                Layout.fillWidth: true
                                visible: !root.emptyFiles && root.session.showsScreen === true
                                compact: true
                                iconName: "display"
                                text: qsTr("Open Screen")
                                onClicked: Models.Canvas.show(root.sessionId, "screen")
                            }
                        }
                    }
                }
            }
        }
    }
    Later {
        id: fileMenu
        sourceComponent: CanvasFileMenu {
            sessionId: root.sessionId
            local: root.session.kind === "local"
            askTitle: root.askTitle
            files: root.files.length
            takesMarks: root.takesMarks && file?.key === root.shownKey
            onAsked: key => root.ask(key)
            // The menu gives the keyboard back first.
            onMarked: Qt.callLater(root.thing.marks.press)
        }
    }
}
