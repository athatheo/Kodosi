pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import Kodosi 1.0
import Kodosi.Models 1.0 as Models

/// The name of the project, its sections and its people.
RowLayout {
    id: root

    required property bool narrow
    readonly property Models.ProjectPage page: Models.Projects.page
    readonly property var project: Models.Projects.selectedProject
    readonly property var content: Models.Projects.content
    readonly property var sessionIds: Models.Projects.sessionIds
    readonly property var tasks: content.tasks || []
    readonly property int doneTasks: tasks.filter(task => task.closed).length
    readonly property int unread: Models.Projects.selectedProject.newMessages || 0
    readonly property bool owner: project.ownerUserId === Models.Account.userId
    property bool renaming: false

    spacing: 10

    ProjectSigil { key: Models.Projects.selectedProjectId; size: 32 }
    ColumnLayout {
        Layout.fillWidth: true
        Layout.maximumWidth: 260
        spacing: 1

        PlainLabel {
            Layout.fillWidth: true
            visible: !root.renaming
            text: root.project.name || ""
            font.pixelSize: KodosiTheme.fontHeadline
            font.weight: Font.DemiBold

            TapHandler {
                enabled: root.owner
                onDoubleTapped: root.renaming = true
            }
        }
        Loader {
            Layout.fillWidth: true
            Layout.preferredHeight: 24
            active: root.renaming
            visible: active
            sourceComponent: RenameField {
                topPadding: 2
                bottomPadding: 2
                font.weight: Font.DemiBold
                name: root.project.name || ""
                Accessible.name: qsTr("Project name")
                onNamed: name => Models.Projects.rename(name)
                onEnded: root.renaming = false
            }
        }
        RowLayout {
            spacing: 5
            visible: !root.renaming
            KIcon { size: KodosiTheme.scaled(10); name: "lock"; solid: true; color: KodosiTheme.inkFaint }
            RollingText {
                Layout.fillWidth: true
                text: qsTr("%n people", "", Models.Projects.members.length) + " · " + qsTr("%n sessions", "", root.sessionIds.length)
                color: KodosiTheme.inkMuted
                font.pixelSize: KodosiTheme.fontCaption
                elide: Text.ElideRight
            }
        }
    }
    Item { Layout.fillWidth: true }
    SegmentedPill {
        warm: true
        terse: root.narrow
        currentValue: root.page.section
        options: [
            { value: Models.ProjectPage.Sessions, label: qsTr("Sessions"), icon: "terminal", count: root.sessionIds.length },
            { value: Models.ProjectPage.Tasks, label: qsTr("Tasks"), count: root.tasks.length - root.doneTasks, progress: root.tasks.length > 0 ? root.doneTasks / root.tasks.length : 0 },
            { value: Models.ProjectPage.Repositories, label: qsTr("Repositories"), icon: "repository", count: (root.content.repositories || []).length }
        ]
        onActivated: value => {
            root.page.section = value;
            if (root.narrow)
                root.page.showsChat = false;
        }
    }
    Item { Layout.fillWidth: true }
    ProjectPeople {
        owner: root.owner
    }
    KIconButton {
        visible: root.page.showsChat
        glyph: "chats"
        size: 30
        active: true
        Accessible.name: qsTr("Hide chat")
        onClicked: root.page.showsChat = false
    }
    KKey {
        id: conversationKey

        readonly property var last: (root.content.messages || []).slice(-1)[0] || null
        readonly property var terminal: Models.Sessions.of(last?.terminalId ?? "").fields

        visible: !root.page.showsChat
        implicitHeight: 30
        implicitWidth: keyRow.implicitWidth + (root.unread > 0 || root.page.returned.length > 0 ? 14 : 10)
        radius: height / 2
        give: 0.96
        Accessible.name: qsTr("Show chat")
        Accessible.description: root.page.returned || (root.unread > 0 ? qsTr("%n new messages", "", root.unread) : "")
        background: Raised {
            radius: height / 2
            fill: conversationKey.hovered ? KodosiTheme.lifted : KodosiTheme.raised
            elevation: conversationKey.hovered ? 2 : 1
        }
        contentItem: Item {
            RowLayout {
                id: keyRow
                x: 5
                anchors.verticalCenter: parent.verticalCenter
                spacing: 6

                AgentMark {
                    visible: !!conversationKey.terminal.id
                    program: conversationKey.terminal.program || ""
                    session: conversationKey.terminal
                    size: 20
                }
                PersonAvatar {
                    visible: !!conversationKey.last && !conversationKey.terminal.id
                    name: conversationKey.last ? conversationKey.last.agent || conversationKey.last.authorName || "" : ""
                    key: conversationKey.last ? conversationKey.last.authorId || "" : ""
                    isSelf: !!conversationKey.last && !conversationKey.last.agent && conversationKey.last.authorId === Models.Account.userId
                    size: 20
                }
                KIcon {
                    visible: !conversationKey.last
                    Layout.preferredWidth: 20
                    Layout.preferredHeight: 14
                    name: "chats"
                    color: KodosiTheme.inkMuted
                }
                NewDot { visible: root.page.returned.length > 0; size: 6; color: KodosiTheme.caution }
                RollingText {
                    visible: root.unread > 0 && root.page.returned.length === 0
                    text: String(root.unread)
                    color: KodosiTheme.accentStrong
                    font.pixelSize: KodosiTheme.fontCaption
                    font.weight: Font.DemiBold
                }
            }
        }
        onClicked: root.page.showsChat = true
    }
    KIconButton {
        glyph: "more"
        size: 30
        open: options.opened
        Accessible.name: qsTr("Project options")
        onClicked: options.toggle()

        KeyPopup {
            id: options
            trailing: true
            sourceComponent: KMenu {
                minimumWidth: 224

                KMenuItem { text: qsTr("Rename"); iconName: "edit"; enabled: root.owner; onTriggered: root.renaming = true }
                KMenuItem { text: qsTr("Copy agent instructions"); iconName: "agent"; onTriggered: Models.Projects.copyAgentInstructions() }
                KMenuItem { text: qsTr("Refresh"); iconName: "refresh"; onTriggered: Models.Projects.act({ type: "read" }) }
                KMenuSeparator {}
                KMenuItem { text: root.owner ? qsTr("Delete project…") : qsTr("Leave project…"); iconName: root.owner ? "trash" : "leave"; destructive: true; onTriggered: (remove.made() as Question).open() }
            }
        }
        Later {
            id: remove
            sourceComponent: Question {
                destructive: true
                title: root.owner ? qsTr("Delete %1?").arg(root.project.name || "") : qsTr("Leave %1?").arg(root.project.name || "")
                message: root.owner ? qsTr("Kodosi deletes the chat and tasks for everyone. The sessions keep running.") : qsTr("You lose its sessions and conversation until someone invites you again.")
                action: root.owner ? qsTr("Delete") : qsTr("Leave")
                onAccepted: root.owner ? Models.Projects.remove() : Models.Projects.leave()
            }
        }
    }
}
