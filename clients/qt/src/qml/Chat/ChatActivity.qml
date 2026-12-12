pragma ComponentBehavior: Bound
pragma Translator: "ChatDock"

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Flickable {
    id: root

    required property Models.SessionChat chat
    required property var session
    required property Look look
    required property string agent
    required property real room
    property bool followsQueue: true
    property Item reading
    property real readingOffset: 0

    signal terminalRequested()
    signal linkActivated(string link)
    signal pictureOpened(string name)

    readonly property bool hasContent: chat.tasks.length > 0 || chat.helpers.length > 0 || chat.queued.length > 0

    visible: hasContent
    implicitHeight: Math.min(contentHeight, room)
    contentHeight: activity.implicitHeight
    contentWidth: width
    clip: true
    interactive: contentHeight > height
    boundsBehavior: Flickable.StopAtBounds
    // Software-rendered Shape icons can escape a Flickable's clip.
    layer.enabled: interactive && GraphicsInfo.api === GraphicsInfo.Software
    ScrollBar.vertical: KScrollBar {
        id: bar

        prominent: root.interactive
        onPressedChanged: if (!pressed) root.rememberPosition()
    }

    function rememberPosition(): void {
        followsQueue = atYEnd
        reading = null
        if (!followsQueue) {
            for (let i = 0; i < queue.count; ++i) {
                const row = queue.itemAt(i)
                if (row && row.y <= contentY + activity.spacing && row.y + row.height > contentY) {
                    reading = row
                    readingOffset = contentY - row.y
                    break
                }
            }
        }
    }

    function followQueue(): void {
        if (moving || bar.pressed)
            return
        if (!interactive) {
            reading = null
            followsQueue = true
        } else if (followsQueue && chat.queued.length > 0) {
            contentY = originY + contentHeight - height
        } else if (reading) {
            contentY = Math.max(originY, Math.min(reading.y + readingOffset, originY + contentHeight - height))
        }
    }

    onChatChanged: {
        tasks.open = false
        helpers.open = false
        helpers.saying = []
        reading = null
        followsQueue = true
        contentY = originY
        Qt.callLater(followQueue)
    }
    onMovementEnded: rememberPosition()
    onContentHeightChanged: Qt.callLater(followQueue)
    onHeightChanged: Qt.callLater(followQueue)

    ColumnLayout {
        id: activity

        width: root.width
        spacing: 8

        Item {
            id: tasks

            readonly property var list: root.chat.tasks
            readonly property int done: list.filter(task => task.state === "done").length
            readonly property var current: list.find(task => task.state === "working") || list.find(task => task.state === "pending") || null
            property bool open: false

            Layout.fillWidth: true
            implicitHeight: taskColumn.implicitHeight + 4
            visible: list.length > 0

            Bezel {
                anchors.fill: parent
                radius: 13
                quiet: true
                look: root.look
                fill: root.look.raised
            }
            Column {
                id: taskColumn

                x: 10
                y: 2
                width: parent.width - 20

                AbstractButton {
                    id: tasksKey

                    width: parent.width
                    implicitHeight: KodosiTheme.scaled(22)
                    hoverEnabled: true
                    activeFocusOnTab: true
                    objectName: "chat.tasks"
                    Accessible.role: Accessible.Button
                    Accessible.name: qsTr("Tasks: %1 of %2 done").arg(tasks.done).arg(tasks.list.length)
                    Accessible.description: tasks.open ? qsTr("Hide the tasks") : qsTr("Show the tasks")
                    ToolTip.visible: hovered
                    ToolTip.text: Accessible.description
                    ToolTip.delay: Tip.delay
                    onClicked: tasks.open = !tasks.open

                    background: Rectangle {
                        radius: KodosiTheme.radiusXs
                        color: "transparent"
                        border.width: tasksKey.visualFocus ? 1.5 : 0
                        border.color: root.look.accentStrong
                    }
                    contentItem: RowLayout {
                        spacing: 7

                        KIcon {
                            Layout.preferredWidth: KodosiTheme.scaled(11)
                            Layout.preferredHeight: KodosiTheme.scaled(11)
                            name: "tasks"
                            color: root.look.inkMuted
                        }
                        PlainLabel {
                            text: tasks.done + "/" + tasks.list.length
                            color: root.look.inkMuted
                            font.family: "monospace"
                            font.pixelSize: KodosiTheme.fontCaption
                        }
                        RollingText {
                            Layout.fillWidth: true
                            visible: !tasks.open && tasks.current !== null
                            text: tasks.current ? tasks.current.text : ""
                            color: root.look.ink
                            font.pixelSize: KodosiTheme.fontFootnote
                            elide: Text.ElideRight
                        }
                        Item {
                            Layout.fillWidth: true
                            visible: tasks.open || tasks.current === null
                        }
                        KIcon {
                            Layout.preferredWidth: KodosiTheme.scaled(11)
                            Layout.preferredHeight: KodosiTheme.scaled(11)
                            name: "disclosure"
                            rotation: tasks.open ? 90 : 0
                            color: root.look.inkFaint

                            Behavior on rotation { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
                        }
                    }
                }
                Column {
                    width: parent.width
                    visible: tasks.open
                    leftPadding: 2
                    bottomPadding: 4
                    spacing: 3

                    Repeater {
                        model: tasks.open ? tasks.list : []

                        Row {
                            id: task

                            required property var modelData

                            width: parent.width
                            spacing: 7
                            Accessible.role: Accessible.StaticText
                            Accessible.name: modelData.state === "done" ? qsTr("Done") + ", " + modelData.text : modelData.text

                            Item {
                                width: 12
                                height: 15

                                KIcon {
                                    anchors.centerIn: parent
                                    width: 12
                                    height: 12
                                    visible: task.modelData.state === "done"
                                    name: "check"
                                    color: root.look.ready
                                }
                                Rectangle {
                                    anchors.centerIn: parent
                                    visible: task.modelData.state !== "done"
                                    width: 7
                                    height: 7
                                    radius: 3.5
                                    color: task.modelData.state === "working" ? root.look.ink : "transparent"
                                    border.width: task.modelData.state === "working" ? 0 : 1.2
                                    border.color: root.look.inkFaint
                                }
                            }
                            PlainLabel {
                                width: parent.width - 19
                                text: task.modelData.text
                                color: task.modelData.state === "working" ? root.look.ink : root.look.inkMuted
                                font.pixelSize: KodosiTheme.fontFootnote
                                wrapMode: Text.WordWrap
                            }
                        }
                    }
                }
            }
        }
        Item {
            id: helpers

            readonly property var list: root.chat.helpers
            property bool open: false
            property var saying: []

            Layout.fillWidth: true
            implicitHeight: helperColumn.implicitHeight + 4
            visible: list.length > 0

            Bezel {
                anchors.fill: parent
                radius: 13
                quiet: true
                look: root.look
                fill: root.look.raised
            }
            Column {
                id: helperColumn

                x: 10
                y: 2
                width: parent.width - 20

                AbstractButton {
                    id: helpersKey

                    width: parent.width
                    implicitHeight: KodosiTheme.scaled(22)
                    hoverEnabled: true
                    activeFocusOnTab: true
                    objectName: "chat.helpers"
                    Accessible.role: Accessible.Button
                    Accessible.name: helpersWords.text
                    Accessible.description: helpers.open ? qsTr("Hide the helpers") : qsTr("Show the helpers")
                    ToolTip.visible: hovered
                    ToolTip.text: Accessible.description
                    ToolTip.delay: Tip.delay
                    onClicked: helpers.open = !helpers.open

                    background: Rectangle {
                        radius: KodosiTheme.radiusXs
                        color: "transparent"
                        border.width: helpersKey.visualFocus ? 1.5 : 0
                        border.color: root.look.accentStrong
                    }
                    contentItem: RowLayout {
                        spacing: 7

                        KIcon {
                            Layout.preferredWidth: KodosiTheme.scaled(11)
                            Layout.preferredHeight: KodosiTheme.scaled(11)
                            name: "agents"
                            color: root.look.inkMuted
                        }
                        PlainLabel {
                            id: helpersWords

                            Layout.fillWidth: true
                            text: qsTr("%n helpers work", "", helpers.list.length)
                            color: root.look.inkMuted
                            font.pixelSize: KodosiTheme.fontFootnote
                            elide: Text.ElideRight
                        }
                        KIcon {
                            Layout.preferredWidth: KodosiTheme.scaled(11)
                            Layout.preferredHeight: KodosiTheme.scaled(11)
                            name: "disclosure"
                            rotation: helpers.open ? 90 : 0
                            color: root.look.inkFaint

                            Behavior on rotation { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
                        }
                    }
                }
                Column {
                    width: parent.width
                    visible: helpers.open
                    leftPadding: 2
                    bottomPadding: 6
                    spacing: 8

                    Repeater {
                        model: Models.KeyedList { values: helpers.open ? helpers.list : [] }

                        AbstractButton {
                            id: helper

                            required property var modelData
                            readonly property string name: modelData.name || ""
                            readonly property string task: modelData.task || ""
                            readonly property int steps: modelData.steps ?? 0
                            readonly property var doing: modelData.doing || null
                            readonly property string said: modelData.said || ""
                            readonly property string saidWords: modelData.saidWords || ""
                            readonly property bool says: helpers.saying.includes(modelData.id)
                            readonly property string stepWords: qsTr("%n steps", "", steps)

                            width: parent.width - 2
                            implicitHeight: helperRow.implicitHeight
                            enabled: said.length > 0
                            hoverEnabled: enabled
                            activeFocusOnTab: enabled
                            objectName: "chat.helper." + modelData.id
                            Accessible.role: enabled ? Accessible.Button : Accessible.StaticText
                            Accessible.name: [name.length > 0 && task.length > 0 ? name + " · " + task : name + task, doing ? doing.target : "",
                                steps > 0 ? stepWords : "", says ? saidWords : ""].filter(part => part.length > 0).join(", ")
                            Accessible.description: !enabled ? "" : says ? qsTr("Hide what the helper said") : qsTr("Show what the helper said")
                            ToolTip.visible: hovered
                            ToolTip.text: Accessible.description
                            ToolTip.delay: Tip.delay
                            onClicked: helpers.saying = says ? helpers.saying.filter(key => key !== modelData.id) : helpers.saying.concat([modelData.id])

                            background: Rectangle {
                                anchors.fill: parent
                                anchors.margins: -3
                                radius: KodosiTheme.radiusXs
                                color: "transparent"
                                border.width: helper.visualFocus ? 1.5 : 0
                                border.color: root.look.accentStrong
                            }
                            contentItem: Row {
                                id: helperRow

                                spacing: 8

                                AgentMark {
                                    size: 18
                                    program: root.session.program || ""
                                    account: root.session.programAccount ?? -1
                                    working: true
                                }
                                Column {
                                    width: helper.width - 26
                                    spacing: 2

                                    Row {
                                        width: parent.width

                                        PlainLabel {
                                            id: kindWords

                                            width: Math.min(implicitWidth, parent.width)
                                            visible: helper.name.length > 0
                                            text: helper.name
                                            color: root.look.ink
                                            font.pixelSize: KodosiTheme.fontFootnote
                                            font.weight: Font.DemiBold
                                            elide: Text.ElideRight
                                        }
                                        PlainLabel {
                                            width: Math.max(0, parent.width - (kindWords.visible ? kindWords.width : 0))
                                            visible: helper.task.length > 0
                                            text: helper.name.length > 0 ? " " + helper.task : helper.task
                                            color: helper.name.length > 0 ? root.look.inkMuted : root.look.ink
                                            font.pixelSize: KodosiTheme.fontFootnote
                                            elide: Text.ElideRight
                                        }
                                    }
                                    Row {
                                        width: parent.width
                                        visible: helper.doing !== null || helper.steps > 0
                                        spacing: 6

                                        KIcon {
                                            anchors.verticalCenter: parent.verticalCenter
                                            visible: helper.doing !== null
                                            width: KodosiTheme.scaled(15)
                                            height: KodosiTheme.scaled(11)
                                            name: helper.doing ? helper.doing.icon || "tools" : "tools"
                                            color: root.look.inkFaint
                                        }
                                        PlainLabel {
                                            anchors.verticalCenter: parent.verticalCenter
                                            visible: helper.doing !== null
                                            width: Math.max(0, Math.min(implicitWidth, parent.width - 27 - stepsWords.implicitWidth))
                                            text: helper.doing ? helper.doing.target : ""
                                            color: root.look.inkMuted
                                            font.family: "monospace"
                                            font.pixelSize: KodosiTheme.fontCaption
                                            elide: Text.ElideMiddle
                                        }
                                        PlainLabel {
                                            id: stepsWords

                                            anchors.verticalCenter: parent.verticalCenter
                                            visible: helper.steps > 0
                                            text: helper.stepWords
                                            color: root.look.inkFaint
                                            font.pixelSize: KodosiTheme.fontCaption
                                            font.features: { "tnum": 1 }
                                        }
                                    }
                                    Text {
                                        width: parent.width
                                        visible: helper.says && helper.said.length > 0
                                        topPadding: 2
                                        text: helper.says ? Prose.styled(helper.said, root.look) : ""
                                        textFormat: Text.RichText
                                        wrapMode: Text.Wrap
                                        maximumLineCount: 6
                                        elide: Text.ElideRight
                                        color: root.look.inkMuted
                                        linkColor: root.look.accentStrong
                                        font.family: KodosiTheme.fontFamily
                                        font.pixelSize: KodosiTheme.fontFootnote
                                        onLinkActivated: link => root.linkActivated(link)
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        Repeater {
            id: queue

            model: Models.KeyedList { values: root.chat.queued }

            Item {
                id: waiting

                required property var modelData
                readonly property string refusal: modelData.refused || ""
                readonly property bool terminal: modelData.terminal === true
                readonly property string given: modelData.given || ""
                readonly property string words: modelData.text || ""
                readonly property var pictures: modelData.pictures || []
                readonly property var files: modelData.files || []
                readonly property bool attached: pictures.length > 0 || files.length > 0
                readonly property real widest: Math.max(0, width - (given.length > 0 ? 40 : 68))
                readonly property real gap: words.length > 0 && attached ? 6 : 0
                readonly property real wordsWidth: handed.active ? handed.implicitWidth
                    : (words.length > 0 ? queuedText.implicitWidth : 0) + gap + (attached ? tiles.width : 0)

                Layout.fillWidth: true
                implicitHeight: queuedColumn.implicitHeight

                KIconButton {
                    visible: waiting.given.length === 0
                    x: queuedColumn.x + bubble.x - width - 6
                    y: (bubble.height - height) / 2
                    glyph: "close"
                    size: 22
                    terminalLook: root.look
                    objectName: "chat.queued.remove." + waiting.modelData.id
                    Accessible.id: objectName
                    Accessible.name: qsTr("Remove")
                    onClicked: root.chat.unqueue(waiting.modelData.id)
                }
                Column {
                    id: queuedColumn

                    anchors.right: parent.right
                    width: Math.min(waiting.widest, Math.max(waiting.wordsWidth + 40,
                        showTerminal.visible ? showTerminal.implicitWidth : 0,
                        refusalLabel.visible ? refusalLabel.implicitWidth : 0))
                    spacing: 4

                    Item {
                        id: bubble

                        readonly property real lineHeight: queuedText.contentHeight / Math.max(1, queuedText.lineCount)
                        readonly property real wordsTop: 8 + (tiles.visible ? Math.max(0, (tiles.height - lineHeight) / 2) : 0)

                        anchors.right: parent.right
                        width: Math.min(waiting.wordsWidth + 40, parent.width)
                        height: (handed.active ? handed.height : Math.max(queuedWords.visible ? queuedWords.y - 8 + queuedWords.height : 0,
                            tiles.visible ? tiles.height : 0)) + 16
                        ToolTip.visible: bubbleHover.hovered
                        ToolTip.text: waitingSign.Accessible.name
                        ToolTip.delay: Tip.delay

                        Raised {
                            anchors.fill: parent
                            radius: 14
                            look: root.look
                            fill: root.look.lifted
                        }

                        HoverHandler { id: bubbleHover }

                        KIcon {
                            id: waitingSign

                            x: 12
                            y: bubble.wordsTop + 3
                            width: 10
                            height: 10
                            name: waiting.terminal ? "terminal" : waiting.refusal.length > 0 ? "warning"
                                : waiting.given.length > 0 ? "check" : "clock"
                            color: !waiting.terminal && waiting.refusal.length > 0 ? root.look.caution : root.look.inkFaint
                            Accessible.role: Accessible.StaticText
                            Accessible.name: waiting.terminal ? qsTr("Command needs terminal view")
                                : waiting.refusal.length > 0 ? waiting.refusal
                                : waiting.given === "step" ? qsTr("%1 reads this before its next step.").arg(root.agent)
                                : waiting.given === "turn" ? qsTr("%1 reads this after its turn.").arg(root.agent)
                                : qsTr("Waiting for %1").arg(root.agent)
                        }
                        Item {
                            id: queuedWords

                            x: 28
                            y: bubble.wordsTop
                            visible: !handed.active && waiting.words.length > 0
                            width: Math.max(0, bubble.width - 40 - waiting.gap - (tiles.visible ? tiles.width : 0))
                            height: queuedText.lineCount > 2 ? Math.ceil(bubble.lineHeight * 2) : queuedText.contentHeight
                            clip: true

                            KReadOnlyText {
                                id: queuedText

                                width: parent.width
                                text: waiting.words
                                color: root.look.ink
                                font.pixelSize: KodosiTheme.fontFootnote
                                selectionColor: root.look.accent
                                selectedTextColor: root.look.accentInk
                                objectName: "chat.queued.words." + waiting.modelData.id
                            }
                        }
                        Loader {
                            id: handed

                            x: 28
                            y: 8
                            active: !!waiting.modelData.handoff
                            sourceComponent: ChatHandOff {
                                handoff: waiting.modelData.handoff
                                look: root.look
                                widest: waiting.widest - 40
                                pixelSize: KodosiTheme.fontFootnote
                                markSize: 15
                            }
                        }
                        Flow {
                            id: tiles

                            readonly property real room: (waiting.widest - 40) / (waiting.words.length > 0 ? 2 : 1)

                            x: queuedWords.visible ? queuedWords.x + queuedWords.width + waiting.gap : 28
                            y: 8 + Math.max(0, (bubble.lineHeight - height) / 2)
                            visible: !handed.active && waiting.attached
                            width: Math.min(room, queuedPictures.width + queuedFiles.width
                                + (queuedPictures.visible && queuedFiles.visible ? spacing : 0))
                            spacing: 4

                            ChatPictures {
                                id: queuedPictures

                                chat: root.chat
                                pictures: waiting.pictures
                                kind: "queue"
                                room: tiles.room
                                look: root.look
                                onOpened: name => root.pictureOpened(name)
                            }
                            ChatFiles {
                                id: queuedFiles

                                files: waiting.files
                                size: 24
                                widest: tiles.room
                                look: root.look
                            }
                        }
                    }
                    PlainLabel {
                        id: refusalLabel

                        anchors.right: parent.right
                        width: parent.width
                        visible: !waiting.terminal && text.length > 0
                        text: waiting.refusal
                        color: root.look.caution
                        font.pixelSize: KodosiTheme.fontCaption
                        horizontalAlignment: Text.AlignRight
                        wrapMode: Text.Wrap
                        maximumLineCount: 3
                        elide: Text.ElideRight
                        objectName: "chat.queued.refusal." + waiting.modelData.id
                    }
                    AbstractButton {
                        id: showTerminal

                        anchors.right: parent.right
                        visible: waiting.terminal
                        implicitWidth: showRow.implicitWidth + 16
                        implicitHeight: KodosiTheme.scaled(20)
                        hoverEnabled: true
                        activeFocusOnTab: true
                        objectName: "chat.queued.terminal"
                        Accessible.role: Accessible.Button
                        Accessible.name: showWords.text
                        onClicked: root.terminalRequested()

                        background: Rectangle {
                            radius: height / 2
                            color: root.look.accentSoft
                            border.width: showTerminal.visualFocus ? 1.5 : 0
                            border.color: root.look.accentStrong
                        }
                        contentItem: Item {
                            Row {
                                id: showRow

                                anchors.centerIn: parent
                                spacing: 4

                                KIcon {
                                    anchors.verticalCenter: parent.verticalCenter
                                    width: KodosiTheme.scaled(10)
                                    height: KodosiTheme.scaled(10)
                                    name: "terminal"
                                    color: showWords.color
                                }
                                PlainLabel {
                                    id: showWords

                                    anchors.verticalCenter: parent.verticalCenter
                                    text: qsTr("Command needs terminal view")
                                    color: showTerminal.hovered ? root.look.accent : root.look.accentStrong
                                    font.pixelSize: KodosiTheme.fontCaption
                                    font.weight: Font.Medium
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
