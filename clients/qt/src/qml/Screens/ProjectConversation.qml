pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi 1.0
import Kodosi.Models 1.0 as Models

Item {
    id: root

    readonly property var presentation: Models.Projects.presentation
    readonly property var content: Models.Projects.content
    readonly property var messages: Models.Projects.messages
    readonly property var confirmed: content.messages || []
    readonly property var returned: presentation.returnedPost
    readonly property var sessionsById: {
        const map = {};
        for (const session of Models.Sessions.sessions)
            map[session.id] = session;
        return map;
    }
    readonly property var targets: Mentions.targets(Models.Projects.members, Models.Projects.sessionIds)
    readonly property string query: editor.activeFocus && dismissed !== Mentions.query(editor.text) ? Mentions.query(editor.text) : ""
    readonly property var suggestions: Mentions.suggestions(query, targets, Models.Account.userId)
    readonly property bool canSend: !Models.Projects.busy && !returned && editor.text.trim().length > 0
    property bool copied: false
    property string dismissed: ""
    property int highlighted: 0

    signal terminalRequested(string sessionId)
    signal blockAsked(string handle, string name)
    signal reportAsked(string handle, string name)

    function rememberPosition(): void {
        Models.Projects.setPresentation("followLatest", transcript.atYEnd);
        const position = transcript.readingPosition();
        if (position) {
            Models.Projects.setPresentation("chatAnchor", position.id);
            Models.Projects.setPresentation("chatOffset", position.offset);
        }
    }
    function send(): void {
        dismissed = "";
        Models.Projects.act({ type: "post", text: editor.text.trim() });
    }
    function pick(target: var): void {
        Models.Projects.setPresentation("message", Mentions.complete(editor.text, target));
        editor.cursorPosition = editor.text.length;
        highlighted = 0;
    }

    objectName: "project.conversation"
    Accessible.id: objectName
    onQueryChanged: highlighted = 0
    onVisibleChanged: {
        if (visible && root.presentation.followLatest !== false) {
            Qt.callLater(function() {
                transcript.forceLayout();
                transcript.positionViewAtEnd();
            });
        }
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        RowLayout {
            Layout.fillWidth: true
            Layout.preferredHeight: 46
            Layout.leftMargin: 16
            Layout.rightMargin: 10

            PlainLabel { text: qsTr("Chat"); font.weight: Font.DemiBold; Layout.fillWidth: true }
            KButton {
                compact: true
                variant: KButton.Ghost
                iconName: root.copied ? "check" : "agent"
                text: root.copied ? qsTr("Copied") : qsTr("Bring an agent")
                Accessible.name: qsTr("Copy agent instructions")
                objectName: "project.agent.instructions"
                Accessible.id: objectName
                ToolTip.visible: hovered
                ToolTip.text: qsTr("Copy the instructions. Paste them into your agent.")
                ToolTip.delay: Tip.delay
                onClicked: { Models.Projects.copyAgentInstructions(); root.copied = true; copiedTimer.restart(); }
            }
            KIconButton {
                id: chatOptionsButton
                glyph: "more"
                size: 26
                open: chatOptions.visible
                Accessible.name: qsTr("Chat options")
                objectName: "project.conversation.options"
                Accessible.id: objectName
                ToolTip.visible: hovered
                ToolTip.text: qsTr("Chat options")
                ToolTip.delay: Tip.delay
                onClicked: chatOptions.visible ? chatOptions.close() : chatOptions.open()

                KMenu {
                    id: chatOptions
                    x: chatOptionsButton.width - width
                    y: chatOptionsButton.height + 4
                    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutsideParent
                    transformOrigin: Popup.TopRight
                    KMenuItem {
                        text: qsTr("Clear chat…")
                        iconName: "erase"
                        destructive: true
                        enabled: root.confirmed.length > 0
                        objectName: "project.conversation.clear"
                        onTriggered: clearChat.open()
                    }
                }
            }
        }
        Timer { id: copiedTimer; interval: 2000; onTriggered: root.copied = false }
        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true

            ProjectSkeleton { anchors.fill: parent; visible: !root.content.projectId && !root.presentation.failure && root.messages.length === 0 }
            EmptyState {
                anchors.centerIn: parent
                width: parent.width - 48
                visible: !root.content.projectId && !!root.presentation.failure && root.messages.length === 0
                title: qsTr("The chat did not load")
                KButton { text: qsTr("Try again"); variant: KButton.Primary; onClicked: Models.Projects.act({ type: "read" }) }
            }
            ColumnLayout {
                anchors.centerIn: parent
                width: parent.width - 44
                visible: !!root.content.projectId && root.messages.length === 0
                spacing: 16

                PlainLabel {
                    Layout.fillWidth: true
                    text: qsTr("This is %1").arg(Models.Projects.selectedProject.name || "")
                    font.pixelSize: KodosiTheme.fontHeadline
                    font.weight: Font.DemiBold
                    wrapMode: Text.WordWrap
                }
                Repeater {
                    model: [
                        { icon: "terminal", tint: KodosiTheme.tileGraphite, text: qsTr("Add a session. Everyone here can use it.") },
                        { icon: "agent", tint: KodosiTheme.tileOrange, text: qsTr("Bring an agent. It reads and writes here.") },
                        { icon: "at", tint: KodosiTheme.tileTeal, text: qsTr("Type @ to mention a person or a session.") }
                    ]
                    delegate: RowLayout {
                        id: step
                        required property var modelData
                        Layout.fillWidth: true
                        spacing: 11
                        IconTile { iconName: step.modelData.icon; tint: step.modelData.tint; size: 26 }
                        PlainLabel { Layout.fillWidth: true; text: step.modelData.text; color: KodosiTheme.inkMuted; wrapMode: Text.WordWrap }
                    }
                }
            }
            ChatList {
                id: transcript
                anchors.fill: parent
                anchors.leftMargin: 12
                anchors.rightMargin: 4
                clip: true
                model: root.messages
                spacing: 4
                rightMargin: 10
                reuseItems: true
                ScrollBar.vertical: KScrollBar {}
                onModelChanged: {
                    const projectId = Models.Projects.selectedProjectId;
                    const following = root.presentation.followLatest !== false;
                    const anchor = root.presentation.chatAnchor;
                    const offset = root.presentation.chatOffset || 0;
                    Qt.callLater(function() {
                        if (projectId !== Models.Projects.selectedProjectId) return;
                        transcript.forceLayout();
                        if (following) {
                            transcript.positionViewAtEnd();
                        } else if (anchor) {
                            transcript.restorePosition(anchor, offset, index =>
                                projectId === Models.Projects.selectedProjectId && root.messages[index]?.id === anchor);
                        }
                    });
                }
                onMovementEnded: root.rememberPosition()
                header: Item {
                    readonly property bool trimmed: !root.content.hasOlder && !!root.content.historyTrimmed && root.confirmed.length > 0
                    width: transcript.width - transcript.rightMargin
                    height: root.content.hasOlder || trimmed ? 40 : 8
                    KButton {
                        anchors.centerIn: parent
                        visible: !!root.content.hasOlder && root.confirmed.length > 0
                        compact: true
                        variant: KButton.Ghost
                        iconName: "arrow-up"
                        text: qsTr("Earlier")
                        Accessible.name: qsTr("Earlier messages")
                        objectName: "project.messages.earlier"
                        onClicked: {
                            root.rememberPosition();
                            Models.Projects.setPresentation("followLatest", false);
                            Models.Projects.act({ type: "read", before: root.confirmed[0].position });
                        }
                    }
                    PlainLabel {
                        anchors.centerIn: parent
                        width: parent.width - 24
                        visible: parent.trimmed
                        horizontalAlignment: Text.AlignHCenter
                        wrapMode: Text.WordWrap
                        text: qsTr("Kodosi removed the oldest messages to make space for new ones.")
                        color: KodosiTheme.inkFaint
                        font.pixelSize: KodosiTheme.fontCaption
                    }
                }
                footer: Item { width: 1; height: 8 }
                delegate: Column {
                    id: entry

                    required property var modelData
                    required property int index
                    readonly property var previous: index > 0 ? root.messages[index - 1] : null
                    readonly property date sent: new Date(modelData.createdAt)
                    readonly property bool yours: modelData.authorId === Models.Account.userId
                    readonly property bool own: yours && !modelData.agent
                    readonly property bool pending: modelData.pending === true
                    readonly property bool isAgent: !!modelData.agent
                    readonly property bool deleted: !!modelData.deleted
                    readonly property bool newDay: !previous || new Date(previous.createdAt).toDateString() !== sent.toDateString()
                    readonly property bool grouped: !newDay && !!previous && !previous.deleted && previous.authorId === modelData.authorId
                        && (previous.agent || "") === (modelData.agent || "") && sent.getTime() - new Date(previous.createdAt).getTime() < 300000
                    readonly property var parts: Mentions.said(modelData.text, root.targets)
                    readonly property bool mentionsMe: !own && Mentions.mentions(parts, Models.Account.userId)
                    readonly property var terminal: modelData.terminalId ? (root.sessionsById[modelData.terminalId] || null) : null

                    width: transcript.width - transcript.rightMargin
                    topPadding: grouped ? 0 : 8
                    spacing: 6

                    DayDivider {
                        width: parent.width
                        visible: entry.newDay
                        date: entry.sent
                    }
                    PlainLabel {
                        width: parent.width
                        visible: entry.deleted
                        leftPadding: entry.own ? 0 : 38
                        rightPadding: entry.own ? 4 : 0
                        horizontalAlignment: entry.own ? Text.AlignRight : Text.AlignLeft
                        text: qsTr("Message deleted")
                        color: KodosiTheme.inkFaint
                        font.pixelSize: KodosiTheme.fontFootnote
                        font.italic: true
                    }
                    Item {
                        width: parent.width
                        height: row.implicitHeight + (entry.mentionsMe ? 12 : 0)
                        visible: !entry.deleted

                        Rectangle {
                            anchors.fill: parent
                            visible: entry.mentionsMe
                            radius: KodosiTheme.radiusMd
                            color: KodosiTheme.alpha(KodosiTheme.accentSoft, 0.7)
                        }
                        HoverHandler { id: hover }
                        RowLayout {
                            id: row
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.leftMargin: entry.mentionsMe ? 8 : 0
                            anchors.rightMargin: entry.mentionsMe ? 8 : 0
                            y: entry.mentionsMe ? 6 : 0
                            spacing: 10

                            Item {
                                Layout.alignment: Qt.AlignTop
                                Layout.preferredWidth: 28
                                Layout.preferredHeight: entry.grouped ? 1 : 28
                                visible: !entry.own

                                AgentMark { visible: entry.isAgent && !entry.grouped; kind: Models.DesktopSettings.agentNamed(entry.modelData.agent || ""); size: 28 }
                                PersonAvatar { visible: !entry.isAgent && !entry.grouped; name: entry.modelData.authorName; key: entry.modelData.authorId; size: 28 }
                            }
                            Item {
                                visible: entry.own
                                Layout.fillWidth: true
                                Layout.minimumWidth: 44
                                KIcon {
                                    visible: entry.pending
                                    anchors.right: parent.right
                                    anchors.verticalCenter: parent.verticalCenter
                                    width: KodosiTheme.scaled(12)
                                    height: width
                                    name: "clock"
                                    color: KodosiTheme.inkFaint
                                    Accessible.role: Accessible.StaticText
                                    Accessible.name: qsTranslate("kodosi::SessionChat", "waiting")
                                }
                            }
                            ColumnLayout {
                                Layout.fillWidth: !entry.own
                                Layout.maximumWidth: entry.own ? entry.width - 44 : -1
                                spacing: 3

                                RowLayout {
                                    visible: !entry.own && !entry.grouped
                                    spacing: 6
                                    PlainLabel { text: entry.isAgent ? entry.modelData.agent : entry.modelData.authorName; font.weight: Font.DemiBold }
                                    PlainLabel {
                                        readonly property var author: Models.Projects.members.find(member => member.userId === entry.modelData.authorId)
                                        visible: !entry.isAgent && !!author
                                        text: author ? "@" + author.handle : ""
                                        color: KodosiTheme.inkFaint
                                        font.pixelSize: KodosiTheme.fontCaption
                                    }
                                    PlainLabel { visible: entry.isAgent; text: qsTr("for %1").arg(entry.modelData.authorName); color: KodosiTheme.inkFaint; font.pixelSize: KodosiTheme.fontCaption }
                                    AbstractButton {
                                        id: chip
                                        visible: entry.terminal !== null
                                        implicitHeight: 18
                                        implicitWidth: chipLabel.implicitWidth + 14
                                        hoverEnabled: true
                                        Accessible.name: qsTr("Open %1").arg(entry.terminal ? entry.terminal.name : "")
                                        contentItem: PlainLabel {
                                            id: chipLabel
                                            text: entry.terminal ? entry.terminal.name : ""
                                            color: KodosiTheme.accentStrong
                                            font.pixelSize: KodosiTheme.fontCaption2
                                            font.weight: Font.DemiBold
                                            horizontalAlignment: Text.AlignHCenter
                                            verticalAlignment: Text.AlignVCenter
                                        }
                                        background: Rectangle { radius: 9; color: chip.hovered ? KodosiTheme.mix(KodosiTheme.accentSoft, KodosiTheme.accent, 0.2) : KodosiTheme.accentSoft }
                                        onClicked: root.terminalRequested(entry.modelData.terminalId)
                                    }
                                    PlainLabel { text: Qt.formatTime(entry.sent, "hh:mm"); color: KodosiTheme.inkFaint; font.pixelSize: KodosiTheme.fontCaption2 }
                                    Item { Layout.fillWidth: true }
                                }
                                Item {
                                    Layout.fillWidth: !entry.own
                                    Layout.alignment: entry.own ? Qt.AlignRight : Qt.AlignLeft
                                    implicitWidth: Math.min(body.implicitWidth + (entry.own ? 24 : 0), entry.width - 44)
                                    implicitHeight: body.implicitHeight + (entry.own ? 14 : 0)

                                    Raised {
                                        anchors.fill: parent
                                        visible: entry.own
                                        radius: 14
                                        fill: KodosiTheme.lifted
                                    }

                                    MentionText {
                                        id: body
                                        anchors.fill: parent
                                        anchors.leftMargin: entry.own ? 12 : 0
                                        anchors.rightMargin: entry.own ? 12 : 0
                                        anchors.topMargin: entry.own ? 7 : 0
                                        text: Prose.styled(Mentions.html(entry.parts, Models.Account.userId, KodosiTheme.look), KodosiTheme.look)
                                        parts: entry.parts
                                        selfId: Models.Account.userId
                                        Accessible.name: Mentions.plain(entry.parts)
                                        onLinkActivated: link => {
                                            const terminal = Mentions.terminal(link);
                                            if (terminal.length > 0)
                                                root.terminalRequested(terminal);
                                            else
                                                linkReview.follow(link, "");
                                        }
                                    }
                                }
                            }
                        }
                        Row {
                            anchors.right: parent.right
                            anchors.rightMargin: entry.own ? 0 : 4
                            anchors.top: parent.top
                            anchors.topMargin: -12
                            visible: !entry.pending && (hover.hovered || authorMenu.opened || ownMenu.opened)
                            spacing: 0
                            z: 2

                            Raised { width: actions.width + 6; height: 26; radius: 13; fill: KodosiTheme.lifted; elevation: 1
                                Row {
                                    id: actions
                                    x: 3
                                    KIconButton {
                                        size: 26
                                        glyph: "copy"
                                        Accessible.name: qsTr("Copy")
                                        ToolTip.visible: hovered
                                        ToolTip.text: qsTr("Copy")
                                        onClicked: Models.DesktopFiles.copyText(entry.modelData.text)
                                    }
                                    KIconButton {
                                        size: 26
                                        glyph: "tasks"
                                        Accessible.name: qsTr("Make this a task")
                                        ToolTip.visible: hovered
                                        ToolTip.text: qsTr("Make this a task")
                                        enabled: !Models.Projects.busy
                                        onClicked: Models.Projects.act({ type: "createTask", title: entry.modelData.text.split("\n")[0].slice(0, 120), description: entry.modelData.text, repositoryIds: [] })
                                    }
                                    KIconButton {
                                        id: authorMore

                                        readonly property var author: Models.Projects.members.find(member => member.userId === entry.modelData.authorId && member.userId !== Models.Account.userId) || null
                                        readonly property string fullName: author ? author.displayName || author.handle : ""

                                        size: 26
                                        glyph: "more"
                                        visible: !!author
                                        Accessible.name: qsTr("Options for %1").arg(fullName)
                                        onClicked: authorMenu.popup(authorMore, 0, authorMore.height + 4)

                                        KMenu {
                                            id: authorMenu
                                            KMenuItem {
                                                text: qsTr("Block…")
                                                iconName: "block"
                                                destructive: true
                                                onTriggered: root.blockAsked(authorMore.author.handle, authorMore.fullName)
                                            }
                                            KMenuItem {
                                                text: qsTr("Report…")
                                                iconName: "flag"
                                                destructive: true
                                                onTriggered: root.reportAsked(authorMore.author.handle, authorMore.fullName)
                                            }
                                        }
                                    }
                                    KIconButton {
                                        id: ownMore
                                        size: 26
                                        glyph: "more"
                                        visible: entry.yours
                                        Accessible.name: qsTr("Message options")
                                        onClicked: ownMenu.popup(ownMore, 0, ownMore.height + 4)

                                        KMenu {
                                            id: ownMenu
                                            KMenuItem {
                                                text: qsTr("Delete message…")
                                                iconName: "trash"
                                                destructive: true
                                                onTriggered: deleteMessage.ask(entry.modelData.id)
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                add: Transition {
                    NumberAnimation { properties: "opacity"; from: 0; to: 1; duration: KodosiTheme.motionFade }
                }
            }
            KButton {
                readonly property int unread: root.presentation.unread || 0

                anchors.bottom: parent.bottom
                anchors.horizontalCenter: parent.horizontalCenter
                anchors.bottomMargin: 8
                visible: !transcript.atYEnd && root.messages.length > 0
                compact: true
                variant: unread > 0 ? KButton.Primary : KButton.Secondary
                text: unread > 0 ? qsTr("%n new", "", unread) : qsTr("Latest")
                iconName: "arrow-down"
                objectName: "project.messages.latest"
                Accessible.id: objectName
                onClicked: { transcript.positionViewAtEnd(); Models.Projects.setPresentation("followLatest", true); }
            }
        }
        ColumnLayout {
            visible: !!root.returned
            Layout.fillWidth: true
            Layout.leftMargin: 12
            Layout.rightMargin: 12
            spacing: 4
            PlainLabel {
                Layout.fillWidth: true
                text: root.returned?.text || ""
                wrapMode: Text.Wrap
                maximumLineCount: 2
                elide: Text.ElideRight
            }
            RowLayout {
                KIcon { name: "warning"; color: KodosiTheme.caution }
                PlainLabel {
                    Layout.fillWidth: true
                    text: root.returned?.reason || ""
                    font.pixelSize: KodosiTheme.fontFootnote
                    color: KodosiTheme.inkMuted
                    wrapMode: Text.Wrap
                    maximumLineCount: 3
                    elide: Text.ElideRight
                }
                KButton {
                    objectName: "project.message.restore"
                    Accessible.id: objectName
                    text: qsTr("Add to draft")
                    variant: KButton.Tinted
                    compact: true
                    onClicked: {
                        Models.Projects.resolvePost(true);
                        editor.forceActiveFocus();
                        editor.cursorPosition = editor.text.length;
                    }
                }
                KIconButton {
                    objectName: "project.message.remove"
                    Accessible.id: objectName
                    Accessible.name: qsTranslate("ChatDock", "Remove")
                    glyph: "close"
                    size: 24
                    onClicked: Models.Projects.resolvePost(false)
                }
            }
        }
        MentionList {
            Layout.fillWidth: true
            Layout.leftMargin: 10
            Layout.rightMargin: 10
            Layout.bottomMargin: 6
            visible: root.suggestions.length > 0
            suggestions: root.suggestions
            highlighted: root.highlighted
            identifier: "project.mention"
            onPicked: target => { root.pick(target); editor.forceActiveFocus(); }
        }
        Item {
            Layout.fillWidth: true
            Layout.leftMargin: 10
            Layout.rightMargin: 10
            Layout.bottomMargin: 10
            Layout.topMargin: 4
            implicitHeight: Math.min(150, Math.max(40, editor.implicitHeight + 10))

            ComposerBox { anchors.fill: parent; focused: editor.activeFocus }
            RowLayout {
                anchors.fill: parent
                anchors.margins: 5
                spacing: 4

                KIconButton {
                    Layout.alignment: Qt.AlignBottom
                    size: 30
                    glyph: "at"
                    Accessible.name: qsTr("Mention someone or a session")
                    objectName: "project.message.mention"
                    Accessible.id: objectName
                    onClicked: {
                        root.dismissed = "";
                        Models.Projects.setPresentation("message", Mentions.start(editor.text));
                        editor.forceActiveFocus();
                        editor.cursorPosition = editor.text.length;
                    }
                }
                ScrollView {
                    Layout.fillWidth: true
                    Layout.fillHeight: true

                    TextArea {
                        id: editor
                        text: root.presentation.message || ""
                        onTextChanged: {
                            if (text !== (root.presentation.message || ""))
                                Models.Projects.setPresentation("message", text);
                        }
                        placeholderText: qsTr("Message the project")
                        color: KodosiTheme.ink
                        placeholderTextColor: KodosiTheme.inkFaint
                        selectionColor: KodosiTheme.accent
                        selectedTextColor: KodosiTheme.accentInk
                        wrapMode: TextEdit.Wrap
                        selectByMouse: true
                        font.family: KodosiTheme.fontFamily
                        font.pixelSize: KodosiTheme.fontCallout
                        topPadding: 6
                        bottomPadding: 6
                        leftPadding: 2
                        background: null
                        objectName: "project.message.input"
                        Accessible.id: objectName
                        Accessible.name: qsTr("Message the project")
                        Keys.onPressed: event => {
                            const choosing = root.suggestions.length > 0;
                            if ((event.key === Qt.Key_Return || event.key === Qt.Key_Enter) && !(event.modifiers & Qt.ShiftModifier)) {
                                if (choosing)
                                    root.pick(root.suggestions[Math.min(root.highlighted, root.suggestions.length - 1)]);
                                else if (root.canSend)
                                    root.send();
                                event.accepted = true;
                            } else if (choosing && event.key === Qt.Key_Tab) {
                                root.pick(root.suggestions[Math.min(root.highlighted, root.suggestions.length - 1)]);
                                event.accepted = true;
                            } else if (choosing && (event.key === Qt.Key_Down || event.key === Qt.Key_Up)) {
                                const count = root.suggestions.length;
                                root.highlighted = (Math.min(root.highlighted, count - 1) + (event.key === Qt.Key_Down ? 1 : -1) + count) % count;
                                event.accepted = true;
                            } else if (choosing && event.key === Qt.Key_Escape) {
                                root.dismissed = root.query;
                                event.accepted = true;
                            }
                        }
                    }
                }
                SendKey {
                    Layout.alignment: Qt.AlignBottom
                    ready: root.canSend
                    busy: Models.Projects.busy
                    Accessible.name: qsTr("Send message")
                    objectName: "project.message.send"
                    Accessible.id: objectName
                    onClicked: root.send()
                }
            }
        }
    }
    KDialog {
        id: deleteMessage

        property string messageId: ""

        function ask(id: string): void {
            messageId = id;
            open();
        }

        destructive: true
        title: qsTr("Delete this message?")
        standardButtons: Dialog.Ok | Dialog.Cancel
        onOpened: standardButton(Dialog.Ok).text = qsTr("Delete message")
        onAccepted: Models.Projects.act({ type: "deleteMessage", messageId: deleteMessage.messageId })

        PlainLabel {
            width: 340
            color: KodosiTheme.inkMuted
            wrapMode: Text.WordWrap
            text: qsTr("Everyone in the project sees that a message was deleted.")
        }
    }
    KDialog {
        id: clearChat
        destructive: true
        title: qsTr("Clear the chat for you?")
        standardButtons: Dialog.Ok | Dialog.Cancel
        onOpened: standardButton(Dialog.Ok).text = qsTr("Clear chat")
        onAccepted: Models.Projects.act({ type: "clearConversation" })

        PlainLabel {
            width: 340
            color: KodosiTheme.inkMuted
            wrapMode: Text.WordWrap
            text: qsTr("The messages up to now disappear from all your devices. Everyone else keeps them.")
        }
    }
    LinkDialog {
        id: linkReview
        objectName: "project.linkReview"

        onCopyRequested: target => Models.DesktopFiles.copyText(target)
    }
}
