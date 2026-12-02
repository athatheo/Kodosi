pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Item {
    id: root

    required property Models.SessionChat chat
    required property var session
    required property string sessionId
    required property Look look
    required property string agent
    property real room: 600
    readonly property real askRoom: room - 16 - composerArea.implicitHeight - dock.spacing
        - (tasks.visible ? tasks.implicitHeight + dock.spacing : 0) - (helpers.visible ? helpers.implicitHeight + dock.spacing : 0)
    readonly property bool typed: chat.draft.trim().length > 0
    // Only words answer a question of the agent; the files wait in the draft.
    readonly property bool sendable: typed || ((chat.pictures.length > 0 || chat.files.length > 0 || chat.preparing > 0)
        && !chat.asking)
    // A message waits for its pictures to get ready and for the message before it to go.
    readonly property bool waits: chat.sending || (!chat.asking && chat.preparing > 0)
    readonly property bool stops: chat.working && !sendable
    readonly property bool away: chat.loaded && chat.state === "away"
    readonly property real column: Math.min(760, width - 20)
    readonly property var suggestions: {
        const draft = chat.draft
        if (!draft.startsWith("/") || /\s/.test(draft))
            return []
        const letters = draft.slice(1).toLowerCase()
        const starting = chat.commands.filter(command => command.name.toLowerCase().startsWith(letters))
        if (letters.length === 0)
            return starting
        return starting.concat(chat.commands.filter(command => !command.name.toLowerCase().startsWith(letters)
            && command.name.toLowerCase().includes(letters)))
    }
    readonly property string mentionQuery: (field.activeFocus || peerMenu.visible) && root.dismissed !== Mentions.query(root.chat.draft)
        ? Mentions.query(root.chat.draft) : ""
    readonly property var mentions: root.suggestions.length > 0 ? []
        : Mentions.suggestions(root.mentionQuery, Mentions.peerTargets(root.chat.peers), "")
    property int picked: 0
    property int highlighted: 0
    property string dismissed: ""

    signal sent()
    signal terminalRequested()
    signal linkActivated(string link)
    signal pictureOpened(string name)

    // The key in the corner of a picture or a file of the draft that takes it out of the message.
    component DraftRemoveKey: AbstractButton {
        id: removeKey

        width: 20
        height: 20
        hoverEnabled: true
        // A click leaves the focus in the composer; Tab still reaches the key.
        focusPolicy: Qt.TabFocus
        Accessible.name: qsTr("Remove")
        ToolTip.visible: hovered
        ToolTip.text: Accessible.name
        ToolTip.delay: Tip.delay

        background: Raised {
            radius: height / 2
            look: root.look
            fill: removeKey.hovered ? KodosiTheme.mix(root.look.lifted, root.look.ink, 0.1) : root.look.lifted

            Rectangle {
                anchors.fill: parent
                anchors.margins: -2
                radius: width / 2
                color: "transparent"
                border.width: removeKey.visualFocus ? 1.5 : 0
                border.color: root.look.accentStrong
            }
        }
        contentItem: Item {
            KIcon {
                anchors.centerIn: parent
                width: 10
                height: 10
                name: "close"
                color: removeKey.hovered ? root.look.ink : root.look.inkMuted
            }
        }
    }

    function focusComposer(): void {
        field.forceActiveFocus()
    }
    function send(): void {
        if (!root.sendable || root.waits || !root.chat.canWrite)
            return
        const control = root.chat.control(root.chat.draft)
        if (control.length > 0) {
            root.chat.draft = ""
            root.open(control)
        } else if (root.chat.submit()) {
            root.dismissed = ""
            root.sent()
        }
    }
    function mention(target: var): void {
        root.chat.draft = Mentions.complete(Mentions.start(root.chat.draft), target)
        field.cursorPosition = field.length
        field.forceActiveFocus()
    }
    // A hand-off takes the place of the mention that the draft starts.
    function handOff(target: var): void {
        if (Mentions.query(root.chat.draft).length > 0)
            root.chat.draft = root.chat.draft.substring(0, root.chat.draft.lastIndexOf("@"))
        root.chat.handOff(target.id)
        root.sent()
    }
    function open(control: string): void {
        if (control === "model")
            factsRow.openModel()
        else if (control === "usage")
            factsRow.openUsage()
        else if (control === "settings")
            factsRow.openSettings()
    }
    function move(step: int): bool {
        const count = root.suggestions.length
        if (count === 0) {
            if (root.mentions.length === 0)
                return false
            root.highlighted = (Math.min(root.highlighted, root.mentions.length - 1) + step + root.mentions.length) % root.mentions.length
            return true
        }
        root.picked = (Math.min(root.picked, count - 1) + step + count) % count
        commandView.positionViewAtIndex(root.picked, ListView.Contain)
        return true
    }
    function complete(): bool {
        const count = root.suggestions.length
        if (count === 0) {
            if (root.mentions.length === 0)
                return false
            root.mention(root.mentions[Math.min(root.highlighted, root.mentions.length - 1)])
            return true
        }
        const command = root.suggestions[Math.min(root.picked, count - 1)]
        if (root.chat.draft === "/" + command.name)
            return false
        root.choose(command)
        return true
    }
    function choose(command: var): void {
        root.picked = 0
        if ((command.opens || "").length > 0) {
            root.chat.draft = ""
            root.open(command.opens)
        } else {
            root.chat.draft = "/" + command.name + " "
            field.cursorPosition = field.length
            field.forceActiveFocus()
        }
    }

    implicitHeight: dock.implicitHeight + 12
    objectName: "chat.dock"
    onMentionQueryChanged: root.highlighted = 0

    ColumnLayout {
        id: dock

        x: (root.width - root.column) / 2
        y: 4
        width: root.column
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
            property bool open: true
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
                            readonly property string kind: modelData.kind || ""
                            readonly property string task: modelData.task || ""
                            readonly property int steps: modelData.steps ?? 0
                            readonly property var doing: modelData.doing || null
                            readonly property string said: modelData.said || ""
                            readonly property string saidWords: modelData.saidWords || ""
                            readonly property bool says: helpers.saying.includes(modelData.id)
                            readonly property string stepWords: qsTr("%n steps", "", steps)

                            width: parent.width - 2
                            implicitHeight: helperRow.implicitHeight
                            hoverEnabled: true
                            activeFocusOnTab: true
                            objectName: "chat.helper." + modelData.id
                            Accessible.role: Accessible.Button
                            Accessible.name: [kind.length > 0 && task.length > 0 ? kind + " · " + task : kind + task, doing ? doing.target : "",
                                doing || steps > 0 ? stepWords : "", says ? saidWords : ""].filter(part => part.length > 0).join(", ")
                            Accessible.description: says ? qsTr("Hide what the helper said") : qsTr("Show what the helper said")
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
                                            visible: helper.kind.length > 0
                                            text: helper.kind
                                            color: root.look.ink
                                            font.pixelSize: KodosiTheme.fontFootnote
                                            font.weight: Font.DemiBold
                                            elide: Text.ElideRight
                                        }
                                        PlainLabel {
                                            width: Math.max(0, parent.width - (kindWords.visible ? kindWords.width : 0))
                                            visible: helper.task.length > 0
                                            text: helper.kind.length > 0 ? " · " + helper.task : helper.task
                                            color: helper.kind.length > 0 ? root.look.inkMuted : root.look.ink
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
                readonly property real widest: width - (given.length > 0 ? 40 : 68)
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
                        showTerminal.visible ? showTerminal.implicitWidth : 0))
                    spacing: 4

                    Rectangle {
                        id: bubble

                        readonly property real lineHeight: queuedText.contentHeight / Math.max(1, queuedText.lineCount)
                        // The first line of words stands in the middle of the pictures beside it.
                        readonly property real wordsTop: 8 + (tiles.visible ? Math.max(0, (tiles.height - lineHeight) / 2) : 0)

                        anchors.right: parent.right
                        width: Math.min(waiting.wordsWidth + 40, parent.width)
                        height: (handed.active ? handed.height : Math.max(queuedWords.visible ? queuedWords.y - 8 + queuedWords.height : 0,
                            tiles.visible ? tiles.height : 0)) + 16
                        radius: 16
                        bottomRightRadius: 6
                        color: root.look.accentSoft
                        ToolTip.visible: bubbleHover.hovered
                        ToolTip.text: waitingSign.Accessible.name
                        ToolTip.delay: Tip.delay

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

                            // The words keep at least half of the bubble.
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
        Loader {
            Layout.fillWidth: true
            active: (root.chat.ask.id || "").length > 0
            visible: active
            sourceComponent: ChatAskCard {
                ask: root.chat.ask
                chat: root.chat
                session: root.session
                look: root.look
                room: root.askRoom
                onLinkActivated: link => root.linkActivated(link)
            }
        }
        Repeater {
            model: [root.chat.failure, root.chat.refusal].filter(words => words.length > 0)

            RowLayout {
                id: failure

                required property string modelData

                Layout.fillWidth: true
                Layout.leftMargin: 6
                spacing: 7

                Rectangle {
                    implicitWidth: 6
                    implicitHeight: 6
                    radius: 3
                    color: root.look.caution
                }
                PlainLabel {
                    Layout.fillWidth: true
                    text: failure.modelData
                    color: root.look.inkMuted
                    font.pixelSize: KodosiTheme.fontFootnote
                    wrapMode: Text.WordWrap
                    maximumLineCount: 2
                    elide: Text.ElideRight
                }
            }
        }
        PlainLabel {
            Layout.fillWidth: true
            Layout.topMargin: 10
            Layout.bottomMargin: 10
            visible: root.away
            text: qsTr("No agent runs in this session")
            color: root.look.inkFaint
            font.pixelSize: KodosiTheme.fontFootnote
            horizontalAlignment: Text.AlignHCenter
            objectName: "chat.away"
        }
        Item {
            id: commandList

            readonly property real rowHeight: 30

            Layout.fillWidth: true
            implicitHeight: Math.min(commandView.contentHeight, rowHeight * 6.5) + 8
            visible: root.suggestions.length > 0 && !root.away && root.chat.canWrite
            objectName: "chat.commands"
            Accessible.role: Accessible.List
            Accessible.name: qsTr("Commands")

            Raised {
                anchors.fill: parent
                radius: KodosiTheme.radiusLg
                look: root.look
                fill: root.look.raised
            }
            ListView {
                id: commandView

                anchors.fill: parent
                anchors.margins: 4
                clip: true
                boundsBehavior: Flickable.StopAtBounds
                model: root.suggestions
                ScrollBar.vertical: KScrollBar {}

                delegate: AbstractButton {
                    id: commandRow

                    required property var modelData
                    required property int index

                    width: ListView.view.width
                    implicitHeight: commandList.rowHeight
                    hoverEnabled: true
                    focusPolicy: Qt.NoFocus
                    objectName: "chat.command." + modelData.name
                    Accessible.role: Accessible.Button
                    Accessible.name: "/" + modelData.name
                    Accessible.description: modelData.terminal ? qsTr("Command needs terminal view") : modelData.description || ""
                    onHoveredChanged: {
                        if (hovered)
                            root.picked = index
                    }
                    onClicked: root.choose(modelData)

                    background: SelectionPill {
                        visible: commandRow.index === Math.min(root.picked, root.suggestions.length - 1)
                        look: root.look
                    }
                    contentItem: Item {
                        Row {
                            x: 10
                            width: parent.width - 20
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 10

                            PlainLabel {
                                id: commandName

                                text: "/" + commandRow.modelData.name
                                color: root.look.ink
                                font.family: "monospace"
                                font.pixelSize: KodosiTheme.fontFootnote
                            }
                            PlainLabel {
                                anchors.baseline: commandName.baseline
                                width: Math.max(0, parent.width - commandName.implicitWidth - 10)
                                visible: !commandRow.modelData.terminal
                                text: commandRow.modelData.description || ""
                                color: root.look.inkMuted
                                font.pixelSize: KodosiTheme.fontFootnote
                                elide: Text.ElideRight
                            }
                            Rectangle {
                                anchors.verticalCenter: commandName.verticalCenter
                                visible: commandRow.modelData.terminal === true
                                width: Math.min(viewRow.implicitWidth + 16, Math.max(0, parent.width - commandName.implicitWidth - 10))
                                height: KodosiTheme.scaled(20)
                                radius: height / 2
                                color: root.look.accentSoft
                                clip: true

                                Row {
                                    id: viewRow

                                    anchors.centerIn: parent
                                    spacing: 4

                                    KIcon {
                                        anchors.verticalCenter: parent.verticalCenter
                                        width: KodosiTheme.scaled(10)
                                        height: KodosiTheme.scaled(10)
                                        name: "terminal"
                                        color: root.look.accentStrong
                                    }
                                    PlainLabel {
                                        anchors.verticalCenter: parent.verticalCenter
                                        text: qsTr("Command needs terminal view")
                                        color: root.look.accentStrong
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
        MentionList {
            Layout.fillWidth: true
            visible: root.mentions.length > 0 && !root.away && root.chat.canWrite
            suggestions: root.mentions
            highlighted: root.highlighted
            look: root.look
            identifier: "chat.mention"
            onPicked: target => root.mention(target)
            onMenuRequested: (target, row, position) => {
                peerMenu.target = target
                peerMenu.popupFor(row, position)
            }
        }
        Item {
            id: composerArea

            readonly property real filesHeight: drafted.visible ? drafted.height + 4 : 0

            // One object: the files of the next message, its words, and a row of keys under them,
            // with the facts of the session at the start and what sends the message at the end.
            readonly property real keysHeight: 30

            Layout.fillWidth: true
            visible: !root.away
            implicitHeight: Math.min(176, field.implicitHeight) + filesHeight + keysHeight + 10

            Behavior on implicitHeight { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }

            ComposerBox {
                anchors.fill: parent
                look: root.look
                focused: field.activeFocus
            }
            TapHandler {
                onTapped: field.forceActiveFocus()
            }
            Flow {
                id: drafted

                x: 11
                y: 7
                width: parent.width - 22
                visible: root.chat.pictures.length > 0 || root.chat.files.length > 0 || root.chat.preparing > 0
                spacing: 8

                Repeater {
                    model: root.chat.pictures

                    Item {
                        id: draftPicture

                        required property var modelData
                        required property int index

                        width: 52
                        height: 52
                        objectName: "chat.draft.picture." + index
                        Accessible.role: Accessible.Graphic
                        Accessible.name: qsTr("Picture")

                        Rectangle {
                            id: frame

                            y: 4
                            width: 48
                            height: 48
                            radius: KodosiTheme.radiusMd
                            color: root.look.raised

                            KIcon {
                                anchors.centerIn: parent
                                visible: thumbnail.status !== Image.Ready
                                width: 20
                                height: 20
                                name: "picture"
                                color: root.look.inkMuted
                            }
                            Image {
                                id: thumbnail

                                anchors.fill: parent
                                source: draftPicture.modelData.thumbnail
                                fillMode: Image.PreserveAspectCrop
                                smooth: true
                            }
                            // Qt Quick draws no picture with round corners, so the composer's own
                            // face covers its corners.
                            Rectangle {
                                anchors.fill: parent
                                anchors.margins: -5
                                radius: frame.radius + 5
                                color: "transparent"
                                border.width: 5
                                border.color: root.look.lifted
                            }
                            Rectangle {
                                anchors.fill: parent
                                radius: frame.radius
                                color: "transparent"
                                border.width: 1
                                border.color: KodosiTheme.alpha(root.look.hairline, 0.8)
                            }
                        }
                        DraftRemoveKey {
                            x: frame.width - width + 4
                            objectName: "chat.draft.picture.remove." + draftPicture.index
                            onClicked: root.chat.removePicture(draftPicture.index)
                        }
                    }
                }
                Repeater {
                    model: root.chat.preparing

                    Item {
                        required property int index

                        width: 52
                        height: 52
                        objectName: "chat.draft.picture.preparing." + index
                        Accessible.role: Accessible.Graphic
                        Accessible.name: qsTr("Picture")

                        Rectangle {
                            y: 4
                            width: 48
                            height: 48
                            radius: KodosiTheme.radiusMd
                            color: root.look.raised
                            border.width: 1
                            border.color: KodosiTheme.alpha(root.look.hairline, 0.8)

                            Spinner {
                                anchors.centerIn: parent
                                size: 14
                            }
                        }
                    }
                }
                Repeater {
                    model: root.chat.files

                    Item {
                        id: draftFile

                        required property var modelData
                        required property int index

                        width: fileFrame.width + 4
                        height: 52
                        objectName: "chat.draft.file." + index
                        Accessible.role: Accessible.StaticText
                        Accessible.name: draftFile.modelData.name

                        Rectangle {
                            id: fileFrame

                            y: 4
                            width: fileRow.implicitWidth + 28
                            height: 48
                            radius: KodosiTheme.radiusMd
                            color: root.look.raised
                            border.width: 1
                            border.color: KodosiTheme.alpha(root.look.hairline, 0.8)

                            Row {
                                id: fileRow

                                x: 12
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 8

                                KIcon {
                                    id: fileMark

                                    anchors.verticalCenter: parent.verticalCenter
                                    width: KodosiTheme.scaled(18)
                                    height: width
                                    name: "doc"
                                    color: root.look.inkMuted
                                }
                                PlainLabel {
                                    anchors.verticalCenter: parent.verticalCenter
                                    width: Math.max(0, Math.min(implicitWidth, KodosiTheme.scaled(180),
                                        drafted.width - 4 - 28 - fileMark.width - fileRow.spacing))
                                    text: draftFile.modelData.name
                                    color: root.look.ink
                                    font.pixelSize: KodosiTheme.fontFootnote
                                    elide: Text.ElideMiddle
                                    Accessible.ignored: true
                                }
                            }
                        }
                        DraftRemoveKey {
                            x: fileFrame.width - width + 4
                            objectName: "chat.draft.file.remove." + draftFile.index
                            onClicked: root.chat.removeFile(draftFile.index)
                        }
                    }
                }
            }
            ScrollView {
                anchors.fill: parent
                anchors.margins: 5
                anchors.topMargin: 5 + composerArea.filesHeight
                anchors.bottomMargin: 5 + composerArea.keysHeight

                TextArea {
                    id: field

                    placeholderText: root.chat.asking ? qsTr("Or say what to do instead") : qsTr("Message %1").arg(root.agent)
                    placeholderTextColor: root.look.inkFaint
                    color: root.look.ink
                    selectionColor: root.look.accent
                    selectedTextColor: root.look.accentInk
                    font.family: KodosiTheme.fontFamily
                    font.pixelSize: KodosiTheme.fontBody
                    wrapMode: TextEdit.Wrap
                    topPadding: 7
                    bottomPadding: 4
                    leftPadding: 10
                    rightPadding: 0
                    background: null
                    enabled: root.chat.canWrite
                    objectName: "chat.input"
                    Accessible.id: objectName
                    Accessible.name: placeholderText
                    Component.onCompleted: text = root.chat.draft
                    onTextChanged: root.chat.draft = text
                    Keys.onPressed: event => {
                        if (event.matches(StandardKey.Paste))
                            event.accepted = root.chat.pasteFiles()
                    }
                    Keys.onReturnPressed: event => {
                        if (event.modifiers & (Qt.ShiftModifier | Qt.AltModifier)) {
                            event.accepted = false
                            return
                        }
                        if (!root.complete())
                            root.send()
                    }
                    Keys.onEnterPressed: event => {
                        if (event.modifiers & (Qt.ShiftModifier | Qt.AltModifier)) {
                            event.accepted = false
                            return
                        }
                        if (!root.complete())
                            root.send()
                    }
                    Keys.onUpPressed: event => {
                        event.accepted = root.move(-1)
                    }
                    Keys.onDownPressed: event => {
                        event.accepted = root.move(1)
                    }
                    Keys.onEscapePressed: event => {
                        if (root.mentions.length > 0)
                            root.dismissed = root.mentionQuery
                        else
                            event.accepted = false
                    }
                    Keys.onTabPressed: {
                        if (!root.complete())
                            nextItemInFocusChain(true).forceActiveFocus(Qt.TabFocusReason)
                    }
                    Keys.onBacktabPressed: nextItemInFocusChain(false).forceActiveFocus(Qt.BacktabFocusReason)

                    Connections {
                        function onDraftChanged() {
                            root.picked = 0
                            if (field.text !== root.chat.draft)
                                field.text = root.chat.draft
                        }

                        target: root.chat
                    }
                }
            }
            ChatFacts {
                id: factsRow

                anchors.left: parent.left
                anchors.right: sendSlot.left
                anchors.bottom: parent.bottom
                anchors.leftMargin: 5
                anchors.rightMargin: 6
                anchors.bottomMargin: 5
                height: composerArea.keysHeight
                facts: root.chat.facts
                chat: root.chat
                session: root.session
                sessionId: root.sessionId
                look: root.look
            }
            Item {
                id: sendSlot

                anchors.right: parent.right
                anchors.bottom: parent.bottom
                anchors.margins: 5
                width: 30
                height: 30

                StopKey {
                    anchors.fill: parent
                    visible: opacity > 0
                    opacity: root.stops ? 1 : 0
                    look: root.look
                    objectName: "chat.stop"
                    Accessible.id: objectName
                    onClicked: root.chat.stop()

                    Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionSnappy } }
                }
                SendKey {
                    anchors.fill: parent
                    visible: opacity > 0
                    opacity: root.stops ? 0 : 1
                    ready: root.sendable && !root.waits && root.chat.canWrite
                    look: root.look
                    objectName: "chat.send"
                    Accessible.id: objectName
                    onClicked: root.send()

                    Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionSnappy } }
                }
            }
        }
    }
    ChatPeerMenu {
        id: peerMenu

        identifier: "chat.mention.menu"
        onMentionChosen: target => root.mention(target)
        onHandOffChosen: target => root.handOff(target)
    }
}
