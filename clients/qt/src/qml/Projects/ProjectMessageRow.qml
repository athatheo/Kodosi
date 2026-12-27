pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import Kodosi 1.0
import Kodosi.Models 1.0 as Models

/// A message of the project, with its author unless the same one wrote just before.
Column {
    id: root

    required property var modelData
    required property int index
    /// The message above this one, or null.
    required property var previous
    required property var targets
    /// The session that the agent wrote from, while it runs.
    required property var terminal
    readonly property date sent: new Date(modelData.createdAt)
    readonly property bool yours: modelData.authorId === Models.Account.userId
    readonly property bool own: yours && !modelData.agent
    readonly property bool pending: modelData.pending === true
    readonly property bool isAgent: !!modelData.agent
    readonly property bool deleted: !!modelData.deleted
    readonly property bool newDay: !previous || new Date(previous.createdAt).toDateString() !== sent.toDateString()
    readonly property bool grouped: !newDay && !!previous && !previous.deleted && previous.authorId === modelData.authorId
        && (previous.agent || "") === (modelData.agent || "") && sent.getTime() - new Date(previous.createdAt).getTime() < 300000
    readonly property var parts: Mentions.said(modelData.text, targets)
    readonly property bool mentionsMe: !own && Mentions.mentions(parts, Models.Account.userId)

    signal terminalRequested(string sessionId)
    signal linkActivated(string link)
    signal deleteAsked()

    width: ListView.view ? ListView.view.width - ListView.view.rightMargin : 0
    topPadding: grouped ? 0 : 8
    spacing: 6

    DayDivider {
        width: parent.width
        visible: root.newDay
        date: root.sent
    }
    Footnote {
        width: parent.width
        visible: root.deleted
        leftPadding: root.own ? 0 : 38
        rightPadding: root.own ? 4 : 0
        horizontalAlignment: root.own ? Text.AlignRight : Text.AlignLeft
        text: qsTr("Message deleted")
        color: KodosiTheme.inkFaint
        font.italic: true
    }
    Item {
        width: parent.width
        height: row.implicitHeight + (root.mentionsMe ? 12 : 0)
        visible: !root.deleted

        Rectangle {
            anchors.fill: parent
            visible: root.mentionsMe
            radius: KodosiTheme.radiusMd
            color: KodosiTheme.alpha(KodosiTheme.accentSoft, 0.7)
        }
        HoverHandler { id: hover }
        RowLayout {
            id: row
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.leftMargin: root.mentionsMe ? 8 : 0
            anchors.rightMargin: root.mentionsMe ? 8 : 0
            y: root.mentionsMe ? 6 : 0
            spacing: 10

            Item {
                Layout.alignment: Qt.AlignTop
                Layout.preferredWidth: 28
                Layout.preferredHeight: root.grouped ? 1 : 28
                visible: !root.own

                AgentMark { visible: root.isAgent && !root.grouped; kind: Models.Agents.kindNamed(root.modelData.agent || ""); size: 28 }
                PersonAvatar { visible: !root.isAgent && !root.grouped; name: root.modelData.authorName; key: root.modelData.authorId; size: 28 }
            }
            Item {
                visible: root.own
                Layout.fillWidth: true
                Layout.minimumWidth: 44 - row.spacing
                KIcon {
                    visible: root.pending
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    size: KodosiTheme.scaled(12)
                    name: "clock"
                    color: KodosiTheme.inkFaint
                    Accessible.role: Accessible.StaticText
                    Accessible.name: qsTranslate("ChatWords", "waiting")
                }
            }
            ColumnLayout {
                Layout.fillWidth: !root.own
                Layout.maximumWidth: root.own ? root.width - 44 : -1
                spacing: 3

                RowLayout {
                    visible: !root.own && !root.grouped
                    spacing: 6
                    PlainLabel { text: root.isAgent ? root.modelData.agent : root.modelData.authorName; font.weight: Font.DemiBold }
                    Caption {
                        readonly property var author: Models.Projects.members.find(member => member.userId === root.modelData.authorId)
                        visible: !root.isAgent && !!author
                        text: author ? "@" + author.handle : ""
                    }
                    Caption { visible: root.isAgent; text: qsTr("for %1").arg(root.modelData.authorName) }
                    KKey {
                        id: chip
                        visible: root.terminal !== null
                        implicitHeight: 18
                        implicitWidth: chipLabel.implicitWidth + 14
                        radius: 9
                        Accessible.name: qsTr("Open %1").arg(root.terminal ? root.terminal.name : "")
                        contentItem: PlainLabel {
                            id: chipLabel
                            text: root.terminal ? root.terminal.name : ""
                            color: KodosiTheme.accentStrong
                            font.pixelSize: KodosiTheme.fontCaption2
                            font.weight: Font.DemiBold
                            horizontalAlignment: Text.AlignHCenter
                            verticalAlignment: Text.AlignVCenter
                        }
                        fill: chip.hovered ? KodosiTheme.mix(KodosiTheme.accentSoft, KodosiTheme.accent, 0.2) : KodosiTheme.accentSoft
                        onClicked: root.terminalRequested(root.modelData.terminalId)
                    }
                    PlainLabel { text: root.sent.toLocaleTimeString(Qt.locale(), Locale.ShortFormat); color: KodosiTheme.inkFaint; font.pixelSize: KodosiTheme.fontCaption2 }
                    Item { Layout.fillWidth: true }
                }
                Item {
                    Layout.fillWidth: !root.own
                    Layout.alignment: root.own ? Qt.AlignRight : Qt.AlignLeft
                    implicitWidth: Math.min(body.implicitWidth + (root.own ? 24 : 0), root.width - 44)
                    implicitHeight: body.implicitHeight + (root.own ? 14 : 0)

                    Raised {
                        anchors.fill: parent
                        visible: root.own
                        radius: 14
                        fill: KodosiTheme.lifted
                    }

                    MentionText {
                        id: body
                        anchors.fill: parent
                        anchors.leftMargin: root.own ? 12 : 0
                        anchors.rightMargin: root.own ? 12 : 0
                        anchors.topMargin: root.own ? 7 : 0
                        text: Prose.styled(Mentions.html(root.parts, Models.Account.userId, KodosiTheme.look), KodosiTheme.look)
                        parts: root.parts
                        selfId: Models.Account.userId
                        Accessible.name: Mentions.plain(root.parts)
                        onLinkActivated: link => {
                            const terminal = Mentions.terminal(link);
                            if (terminal.length > 0)
                                root.terminalRequested(terminal);
                            else
                                root.linkActivated(link);
                        }
                    }
                }
            }
        }
        Row {
            anchors.right: parent.right
            anchors.rightMargin: root.own ? 0 : 4
            anchors.top: parent.top
            anchors.topMargin: -12
            visible: !root.pending && (hover.hovered || authorMenu.opened || ownMenu.opened)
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
                        onClicked: Models.DesktopFiles.copyText(root.modelData.text)
                    }
                    KIconButton {
                        size: 26
                        glyph: "tasks"
                        Accessible.name: qsTr("Make this a task")
                        enabled: !Models.Projects.addingTask
                        onClicked: Models.Projects.act({ type: "taskFromMessage", position: root.modelData.position })
                    }
                    KIconButton {
                        id: authorMore

                        readonly property var author: Models.Projects.members.find(member => member.userId === root.modelData.authorId && member.userId !== Models.Account.userId) || null
                        readonly property string fullName: author ? author.displayName || author.handle : ""

                        size: 26
                        glyph: "more"
                        visible: !root.yours
                        open: authorMenu.opened
                        Accessible.name: author ? qsTr("Options for %1").arg(fullName) : qsTr("Message options")
                        onClicked: authorMenu.toggle()

                        KeyPopup {
                            id: authorMenu
                            sourceComponent: KMenu {
                                KMenuItem {
                                    visible: !!authorMore.author
                                    text: qsTr("Block…")
                                    iconName: "block"
                                    destructive: true
                                    onTriggered: Ask.block(authorMore.author.handle, authorMore.fullName)
                                }
                                KMenuItem {
                                    text: qsTr("Report…")
                                    iconName: "flag"
                                    onTriggered: Ask.reportContent({
                                        kind: "projectMessage", projectId: Models.Projects.selectedProjectId, itemId: root.modelData.id
                                    }, root.modelData.text)
                                }
                            }
                        }
                    }
                    KIconButton {
                        size: 26
                        glyph: "more"
                        visible: root.yours
                        open: ownMenu.opened
                        Accessible.name: qsTr("Message options")
                        onClicked: ownMenu.toggle()

                        KeyPopup {
                            id: ownMenu
                            sourceComponent: KMenu {
                                KMenuItem {
                                    text: qsTr("Delete message…")
                                    iconName: "trash"
                                    destructive: true
                                    onTriggered: root.deleteAsked()
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
