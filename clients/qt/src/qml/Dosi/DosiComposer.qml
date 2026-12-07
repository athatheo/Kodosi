pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Item {
    id: root

    readonly property bool typed: Models.Dosi.draft.trim().length > 0 || Models.Dosi.attachmentNames.length > 0
    readonly property bool stops: Models.Dosi.busy && !typed
    readonly property bool focused: field.activeFocus
    readonly property var queued: Models.Dosi.details.queued || []
    readonly property string fragment: focused && !Models.Dosi.asking ? Mentions.queryAt(field) : ""
    readonly property var mentions: {
        if (!fragment || fragment === dismissed)
            return []
        const agents = Models.Sessions.listedSessions.filter(session => !session.dosi && !session.stopped
            && session.status === "running" && session.connectionState !== "blocked"
            && Models.DesktopSettings.agentOf(session.program || "") !== "shell")
        return Mentions.suggestions(fragment, agents.map(session => ({ id: session.id, name: session.name,
            detail: session.hostLabel, program: session.program, kind: "terminal" })), "")
    }
    property int highlighted: 0
    property string dismissed: ""

    onFragmentChanged: {
        highlighted = 0
        dismissed = ""
    }
    function move(step: int): bool {
        if (!mentions.length)
            return false
        highlighted = (Math.min(highlighted, mentions.length - 1) + step + mentions.length) % mentions.length
        return true
    }
    function complete(): bool {
        if (!mentions.length)
            return false
        Mentions.insertAt(field, mentions[Math.min(highlighted, mentions.length - 1)])
        dismissed = root.fragment
        return true
    }

    function focusField(): void {
        field.forceActiveFocus()
    }
    function toEnd(): void {
        field.cursorPosition = field.length
    }

    implicitHeight: column.implicitHeight + 16
    objectName: "dosi.composer"
    onFocusedChanged: Models.DesktopState.dosiComposing = focused
    DropArea {
        anchors.fill: parent
        keys: ["text/uri-list"]
        onDropped: drop => {
            if (drop.hasUrls && !Models.Dosi.sendingFiles) {
                Models.Dosi.addFiles(drop.urls);
                drop.accept(Qt.CopyAction);
            }
        }
    }

    Connections {
        function onDraftChanged() {
            if (field.text !== Models.Dosi.draft)
                field.text = Models.Dosi.draft
        }
        function onAsked() {
            field.forceActiveFocus()
            field.cursorPosition = field.length
        }

        target: Models.Dosi
    }

    Column {
        id: column
        x: 10
        y: 6
        width: parent.width - 20
        spacing: 6

        add: Transition {
            NumberAnimation { property: "opacity"; from: 0; to: 1; duration: KodosiTheme.motionFade }
            NumberAnimation { property: "scale"; from: 0.97; to: 1; duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot }
        }
        move: Transition {
            NumberAnimation { property: "y"; duration: KodosiTheme.motionSpring; easing.type: Easing.OutCubic }
        }

        Repeater {
            model: root.queued

            Item {
                id: waiting

                required property var modelData

                width: column.width
                height: 26

                Bezel {
                    anchors.fill: parent
                    radius: height / 2
                    quiet: true
                    fill: KodosiTheme.raised
                }
                KIcon {
                    id: clock
                    x: 10
                    anchors.verticalCenter: parent.verticalCenter
                    width: 10
                    height: 10
                    name: "clock"
                    color: KodosiTheme.inkFaint
                }
                PlainLabel {
                    anchors.left: clock.right
                    anchors.leftMargin: 6
                    anchors.right: remove.left
                    anchors.rightMargin: 2
                    anchors.verticalCenter: parent.verticalCenter
                    text: [waiting.modelData.text || ""].concat((waiting.modelData.attachments || []).map(file => file.name)).filter(word => word.length > 0).join(" · ")
                    color: KodosiTheme.inkMuted
                    font.pixelSize: KodosiTheme.fontFootnote
                    elide: Text.ElideRight
                }
                KIconButton {
                    id: remove
                    anchors.right: parent.right
                    anchors.rightMargin: 2
                    anchors.verticalCenter: parent.verticalCenter
                    glyph: "close"
                    size: 20
                    objectName: "dosi.queued.remove"
                    Accessible.id: objectName
                    Accessible.name: qsTr("Do not send")
                    onClicked: Models.Dosi.unqueue(waiting.modelData.id)
                }
            }
        }
        Flow {
            visible: Models.Dosi.attachmentNames.length > 0
            width: parent.width
            spacing: 4
            Repeater {
                model: Models.Dosi.attachmentNames
                Row {
                    id: draftFile
                    required property int index
                    required property string modelData
                    ChatFiles {
                        files: [draftFile.modelData]
                        widest: Math.max(50, column.width - 26)
                    }
                    KIconButton {
                        glyph: "close"
                        size: 22
                        enabled: !Models.Dosi.sendingFiles
                        Accessible.name: qsTranslate("ChatDock", "Remove")
                        onClicked: Models.Dosi.removeFile(draftFile.index)
                    }
                }
            }
        }
        MentionList {
            width: column.width
            visible: root.mentions.length > 0
            suggestions: root.mentions
            highlighted: root.highlighted
            identifier: "dosi.mention"
            onPicked: target => {
                if (root.mentions.some(agent => agent.id === target.id && agent.name === target.name)) {
                    Mentions.insertAt(field, target)
                    root.dismissed = root.fragment
                }
            }
        }
        Item {
            id: well

            width: column.width
            height: Math.min(150, Math.max(40, field.implicitHeight + 10))

            Behavior on height { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }

            ComposerBox {
                anchors.fill: parent
                focused: root.focused
                opacity: boxSpot.hidden ? 0 : 1

                FoldSpot {
                    id: boxSpot
                    anchors.fill: parent
                    key: "box"
                    place: "slot"
                    fill: KodosiTheme.lifted
                    radius: 20
                }
            }
            TapHandler {
                onTapped: field.forceActiveFocus()
            }
            RowLayout {
                anchors.fill: parent
                anchors.margins: 5
                spacing: 4

                Item {
                    Layout.alignment: Qt.AlignBottom
                    implicitWidth: 30
                    implicitHeight: 30

                    DosiFace {
                        id: face

                        readonly property point look: Fold.look(face, !Models.Dosi.busy && !root.focused)

                        anchors.centerIn: parent
                        size: 20
                        mood: Models.Dosi.mood === "resting" && root.focused ? "listening" : Models.Dosi.mood
                        lookX: look.x
                        lookY: look.y
                        opacity: faceSpot.hidden ? 0 : 1

                        FoldSpot {
                            id: faceSpot
                            anchors.fill: parent
                            key: "face"
                            place: "slot"
                        }
                    }
                }
                ScrollView {
                    id: input

                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    opacity: arrive.progress
                    transform: Arrive { id: arrive; delay: 120; rise: 0 }
                    onVisibleChanged: {
                        if (visible)
                            arrive.play()
                    }

                    TextArea {
                        id: field

                        placeholderText: qsTr("Ask Dosi")
                        placeholderTextColor: KodosiTheme.inkFaint
                        color: KodosiTheme.ink
                        selectionColor: KodosiTheme.accent
                        selectedTextColor: KodosiTheme.accentInk
                        font.family: KodosiTheme.fontFamily
                        font.pixelSize: KodosiTheme.fontCallout
                        wrapMode: TextEdit.Wrap
                        topPadding: 6
                        bottomPadding: 6
                        leftPadding: 2
                        rightPadding: 0
                        background: null
                        enabled: Models.Dosi.state !== "unavailable"
                        objectName: "dosi.input"
                        Accessible.id: objectName
                        Accessible.name: qsTr("Ask Dosi")
                        Component.onCompleted: text = Models.Dosi.draft
                        onTextChanged: Models.Dosi.draft = text
                        Keys.onPressed: event => {
                            if (event.matches(StandardKey.Paste))
                                event.accepted = Models.Dosi.pasteFiles()
                        }
                        Keys.onReturnPressed: event => {
                            if (event.modifiers & (Qt.ShiftModifier | Qt.AltModifier)) {
                                event.accepted = false
                                return
                            }
                            if (!root.complete())
                                Models.Dosi.send()
                        }
                        Keys.onEnterPressed: event => {
                            if (event.modifiers & (Qt.ShiftModifier | Qt.AltModifier)) {
                                event.accepted = false
                                return
                            }
                            if (!root.complete())
                                Models.Dosi.send()
                        }
                        Keys.onTabPressed: event => event.accepted = root.complete()
                        Keys.onUpPressed: event => event.accepted = root.move(-1)
                        Keys.onDownPressed: event => event.accepted = root.move(1)
                        Keys.onEscapePressed: {
                            if (root.mentions.length)
                                root.dismissed = root.fragment
                            else
                                Models.DesktopState.dosiOpen = false
                        }
                    }
                }
                KIconButton {
                    Layout.alignment: Qt.AlignBottom
                    glyph: "add"
                    size: 30
                    objectName: "dosi.attach"
                    Accessible.id: objectName
                    Accessible.name: qsTr("Attach files")
                    enabled: !Models.Dosi.sendingFiles && Models.Dosi.state !== "off" && Models.Dosi.state !== "unavailable"
                    onClicked: Models.DesktopFiles.requestDosiFiles()
                }
                Item {
                    Layout.alignment: Qt.AlignBottom
                    implicitWidth: 30
                    implicitHeight: 30

                    StopKey {
                        anchors.fill: parent
                        visible: opacity > 0
                        opacity: root.stops ? 1 : 0
                        objectName: "dosi.stop"
                        Accessible.id: objectName
                        ToolTip.text: Models.Shortcuts.hints.stopDosi ? qsTr("Stop (%1)").arg(Models.Shortcuts.hints.stopDosi) : Accessible.name
                        onClicked: Models.Dosi.stop()

                        Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionSnappy } }
                    }
                    SendKey {
                        anchors.fill: parent
                        visible: !root.stops
                        ready: root.typed && !Models.Dosi.sendingFiles
                        busy: Models.Dosi.sendingFiles
                        objectName: "dosi.send"
                        Accessible.id: objectName
                        onClicked: Models.Dosi.send()
                    }
                }
            }
        }
    }
}
