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
    readonly property real aboveComposer: room - 16 - composerArea.implicitHeight - dock.spacing
    readonly property real askRoom: aboveComposer - (activity.visible ? activity.implicitHeight + dock.spacing : 0)
    readonly property bool typed: /\S/.test(chat.draft)
    readonly property bool inTerminal: chat.ask.kind === "terminal"
    readonly property bool sendable: !inTerminal && (typed || ((chat.pictures.length > 0 || chat.files.length > 0 || chat.preparing > 0)
        && !chat.asking))
    readonly property bool waits: chat.sending || (!chat.asking && chat.preparing > 0)
    readonly property bool stops: chat.working && !sendable
    readonly property bool away: chat.loaded && chat.state === "away"
    readonly property real column: Math.min(760, width - 20)
    readonly property var suggestions: {
        const draft = chat.draft
        if (draft.length === 0 || draft[0] !== "/" || draft.length > 64 || /\s/.test(draft))
            return []
        const letters = draft.slice(1).toLowerCase()
        const starting = chat.commands.filter(command => command.name.toLowerCase().startsWith(letters))
        if (letters.length === 0)
            return starting
        const rest = chat.commands.filter(command => !command.name.toLowerCase().startsWith(letters))
        return starting.concat(rest.filter(command => command.name.toLowerCase().includes(letters)),
            rest.filter(command => !command.name.toLowerCase().includes(letters)
                && command.description.toLowerCase().includes(letters)))
    }
    readonly property string fragment: Mentions.queryAt(field)
    readonly property string mentionQuery: (field.activeFocus || peerMenu.visible) && root.dismissed !== fragment ? fragment : ""
    readonly property var mentions: root.suggestions.length > 0 ? []
        : Mentions.suggestions(root.mentionQuery, Mentions.peerTargets(root.chat.peers), "")
    readonly property bool offersCommands: suggestions.length > 0 && !away && chat.canWrite
    readonly property bool offersMentions: mentions.length > 0 && !away && chat.canWrite
    property int picked: 0
    property int highlighted: 0
    property string dismissed: ""

    signal sent()
    signal terminalRequested()
    signal linkActivated(string link)
    signal pictureOpened(string name)

    component DraftRemoveKey: AbstractButton {
        id: removeKey

        width: 20
        height: 20
        hoverEnabled: true
        focusPolicy: Qt.TabFocus
        onActiveFocusChanged: if (activeFocus) tray.reveal(parent)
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
        Mentions.insertAt(field, target)
    }
    function handOff(target: var): void {
        if (!root.fragment || !root.chat.handOff(target.id))
            return
        const at = field.cursorPosition - root.fragment.length
        root.chat.draft = field.text.slice(0, at) + field.text.slice(field.cursorPosition)
        field.cursorPosition = at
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
            field.forceActiveFocus()
        }
    }

    implicitHeight: Math.min(room, dock.implicitHeight + 12)
    objectName: "chat.dock"
    onMentionQueryChanged: root.highlighted = 0
    onChatChanged: field.show(root.chat.draft)

    ColumnLayout {
        id: dock

        x: (root.width - root.column) / 2
        y: 4
        width: root.column
        // Share a short tile between the scrollable sections. Leave the controls and notices at their natural size.
        height: Math.min(implicitHeight, Math.max(0, root.height - 12))
        spacing: 8

        Flickable {
            id: panels

            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.minimumHeight: Math.min(implicitHeight, 56)
            // A hidden layout may not measure newly arrived rows. Show it
            // from the content first so an empty dock can grow again.
            visible: activity.hasContent || questions.count > 0 || notices.count > 0 || root.away
                || root.offersCommands || root.offersMentions
            implicitHeight: stack.implicitHeight
            contentHeight: stack.height
            contentWidth: width
            interactive: contentHeight > height
            clip: interactive
            boundsBehavior: Flickable.StopAtBounds
            ScrollBar.vertical: KScrollBar {}

            // Once even the smallest rows no longer fit, keep the composer and its suggestions together.
            function showBottom(): void {
                contentY = Math.max(0, contentHeight - height)
            }

            onHeightChanged: Qt.callLater(showBottom)
            onContentHeightChanged: Qt.callLater(showBottom)

            ColumnLayout {
                id: stack

                width: panels.width
                height: Math.max(panels.height, Layout.minimumHeight)
                spacing: dock.spacing

                ChatActivity {
                    id: activity

                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.minimumHeight: Math.min(implicitHeight, 28)
                    chat: root.chat
                    session: root.session
                    look: root.look
                    agent: root.agent
                    room: Math.max(48, Math.min(KodosiTheme.scaled(220), root.aboveComposer * (root.chat.ask.id ? 0.22 : 0.4)))
                    onTerminalRequested: root.terminalRequested()
                    onLinkActivated: link => root.linkActivated(link)
                    onPictureOpened: name => root.pictureOpened(name)
                }
                Repeater {
                    id: questions
                    model: root.chat.ask.id ? [root.chat.ask] : []
                    ChatAskCard {
                        required property var modelData
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        Layout.minimumHeight: 76
                        enabled: root.chat.canWrite
                        ask: modelData
                        chat: root.chat
                        session: root.session
                        look: root.look
                        room: root.askRoom
                        onTerminalRequested: root.terminalRequested()
                        onLinkActivated: link => root.linkActivated(link)
                    }
                }
                Repeater {
                    id: notices
                    readonly property string warning: !root.chat.unconfirmed ? ""
                        : root.chat.canWrite ? qsTr("Your answer was not confirmed. Check before sending again.")
                        : qsTranslate("ReconnectingNotice", "Reconnecting")
                    model: [root.chat.failure || warning, root.chat.refusal].filter(words => words.length > 0)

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
                            maximumLineCount: 3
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

                    readonly property real rowHeight: KodosiTheme.scaled(44)

                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.minimumHeight: Math.min(implicitHeight, rowHeight + 8)
                    implicitHeight: Math.min(commandView.contentHeight, rowHeight * 6.5) + 8
                    visible: root.offersCommands
                    objectName: "chat.commands"
                    Accessible.role: Accessible.List
                    Accessible.name: qsTr("Commands")

                    Raised {
                        anchors.fill: parent
                        radius: KodosiTheme.radiusLg
                        look: root.look
                        fill: root.look.raised
                    }
                    SuggestionList {
                        id: commandView

                        anchors.fill: parent
                        anchors.margins: 4
                        model: root.suggestions
                        highlighted: root.picked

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
                            Accessible.description: [modelData.hint, modelData.origin, modelData.description,
                                modelData.terminal ? qsTr("Command needs terminal view") : ""].filter(Boolean).join(" · ")
                            onHoveredChanged: {
                                if (hovered)
                                    root.picked = index
                            }
                            onClicked: root.choose(modelData)

                            background: SelectionPill {
                                visible: commandRow.ListView.isCurrentItem
                                look: root.look
                            }
                            contentItem: Item {
                                PlainLabel {
                                    x: 10
                                    anchors.bottom: parent.bottom
                                    anchors.bottomMargin: 2
                                    width: parent.width - 20
                                    text: [commandRow.modelData.origin, commandRow.modelData.description].filter(Boolean).join("  ")
                                    color: root.look.inkMuted
                                    font.pixelSize: KodosiTheme.fontCaption
                                    elide: Text.ElideRight
                                }
                                Row {
                                    x: 10
                                    width: parent.width - 20
                                    anchors.top: parent.top
                                    anchors.topMargin: 2
                                    spacing: 10

                                    PlainLabel {
                                        id: commandName

                                        width: Math.min(implicitWidth, parent.width * (commandRow.modelData.terminal ? 0.6 : 1))
                                        text: "/" + commandRow.modelData.name + (commandRow.modelData.hint ? " " + commandRow.modelData.hint : "")
                                        color: root.look.ink
                                        font.family: "monospace"
                                        font.pixelSize: KodosiTheme.fontFootnote
                                        elide: Text.ElideRight
                                    }
                                    Rectangle {
                                        anchors.verticalCenter: commandName.verticalCenter
                                        visible: commandRow.modelData.terminal === true
                                        width: Math.min(viewRow.implicitWidth + 16, Math.max(0, parent.width - commandName.width - 10))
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
                    Layout.fillHeight: true
                    Layout.minimumHeight: 42
                    visible: root.offersMentions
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
            }
        }
        Item {
            id: composerArea

            readonly property real filesHeight: tray.visible ? tray.height + 4 : 0
            readonly property real keysHeight: 30
            readonly property real minimumText: Math.min(field.implicitHeight, 40)

            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.minimumHeight: minimumText + keysHeight + 10 + (tray.visible ? 36 : 0)
            visible: !root.away
            implicitHeight: Math.min(176, field.implicitHeight) + keysHeight + 10 + (tray.visible ? tray.implicitHeight + 4 : 0)

            Behavior on implicitHeight { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }

            ComposerBox {
                anchors.fill: parent
                look: root.look
                focused: field.activeFocus
            }
            TapHandler {
                onTapped: field.forceActiveFocus()
            }
            Flickable {
                id: tray

                x: 11
                y: 7
                width: parent.width - 22
                visible: root.chat.pictures.length > 0 || root.chat.files.length > 0 || root.chat.preparing > 0
                implicitHeight: Math.min(contentHeight, 112)
                height: Math.max(0, Math.min(implicitHeight, parent.height - composerArea.keysHeight - composerArea.minimumText - 14))
                contentWidth: width
                contentHeight: drafted.implicitHeight
                interactive: contentHeight > height
                clip: true
                boundsBehavior: Flickable.StopAtBounds
                ScrollBar.vertical: KScrollBar {}

                function reveal(entry: Item): void {
                    const bottom = entry.y + Math.min(entry.height, height)
                    if (entry.y < contentY)
                        contentY = entry.y
                    else if (bottom > contentY + height)
                        contentY = bottom - height
                }

                Flow {
                    id: drafted

                    width: tray.width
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
            }
            ScrollView {
                anchors.fill: parent
                anchors.margins: 5
                anchors.topMargin: 5 + composerArea.filesHeight
                anchors.bottomMargin: 5 + composerArea.keysHeight

                TextArea {
                    id: field

                    function show(draft: string): void {
                        if (text === draft)
                            return
                        text = draft
                        cursorPosition = length
                    }

                    placeholderText: root.inTerminal ? "" : root.chat.asking ? qsTr("Or say what to do instead") : qsTr("Message %1").arg(root.agent)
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
                    enabled: root.chat.canWrite && !root.inTerminal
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
                            field.show(root.chat.draft)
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
                    enabled: root.chat.canWrite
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
