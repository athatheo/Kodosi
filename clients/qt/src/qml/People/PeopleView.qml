pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// The friends of a person, who wants to be one, and whom they blocked.
Item {
    id: root

    readonly property bool accountReady: Models.Account.ready
    readonly property var friends: Models.People.friends
    property bool copied: false

    function add(): void {
        if (handle.text.trim().length === 0)
            return;
        Models.People.befriend(handle.text);
        handle.clear();
    }

    EmptyState {
        anchors.centerIn: parent
        width: Math.min(420, parent.width - 48)
        visible: !root.accountReady
        title: qsTr("Friends can join your sessions")
        message: qsTr("Add a friend by name. You choose each session that you share.")
        art: Row {
            spacing: -10
            PersonAvatar { name: "M"; key: "people-a"; size: 44; ring: KodosiTheme.surface }
            PersonAvatar { name: "K"; isSelf: true; size: 44; ring: KodosiTheme.surface }
            PersonAvatar { name: "D"; key: "people-c"; size: 44; ring: KodosiTheme.surface }
        }

        KButton {
            variant: KButton.Primary
            large: true
            text: Models.Account.signedIn ? qsTr("Approve this device") : qsTr("Sign in")
            onClicked: Ask.signIn()
        }
    }
    KScrollView {
        id: peopleScroll
        anchors.fill: parent
        visible: root.accountReady
        contentWidth: availableWidth

        ColumnLayout {
            x: 36
            width: Math.min(1028, peopleScroll.availableWidth - 72)
            spacing: 22

            ColumnLayout {
                Layout.topMargin: 50
                spacing: 4
                PlainLabel { text: qsTr("Friends"); font.pixelSize: KodosiTheme.fontLarge; font.weight: Font.DemiBold; font.letterSpacing: -0.6 }
                Footnote { text: qsTr("%n friends", "", root.friends.length) }
            }
            RowLayout {
                Layout.fillWidth: true
                spacing: 10

                Item {
                    Layout.fillWidth: true
                    Layout.preferredWidth: 440
                    Layout.maximumWidth: 440
                    implicitHeight: 40

                    Well { anchors.fill: parent; radius: 20 }
                    RowLayout {
                        anchors.fill: parent
                        anchors.leftMargin: 14
                        anchors.rightMargin: 5
                        spacing: 8

                        KIcon { size: KodosiTheme.scaled(14); name: "person-add"; color: KodosiTheme.inkFaint }
                        LineInput {
                            id: handle
                            Layout.fillWidth: true
                            placeholderText: qsTr("Add a friend by username or invite")
                            Accessible.name: qsTr("Username or invite")
                            onAccepted: root.add()
                        }
                        KButton {
                            compact: true
                            variant: KButton.Primary
                            enabled: handle.text.trim().length > 0
                            text: qsTr("Add")

                            onClicked: root.add()
                        }
                    }
                }
                KButton {
                    variant: KButton.Ghost
                    iconName: root.copied ? "check" : "copy"
                    text: root.copied ? qsTr("Copied") : qsTr("Copy my invite")

                    onClicked: Models.People.copyInvite()
                }
                Timer { id: copiedTimer; interval: 2000; onTriggered: root.copied = false }
                Connections {
                    target: Models.People
                    function onInviteCopied() {
                        root.copied = true;
                        copiedTimer.restart();
                    }
                }
                Item { Layout.fillWidth: true }
            }
            Repeater {
                model: Models.People.incoming

                FriendRequestCard {
                    Layout.fillWidth: true
                    Layout.maximumWidth: 720
                }
            }
            Flow {
                Layout.fillWidth: true
                visible: Models.People.outgoing.length > 0
                spacing: 8

                Repeater {
                    model: Models.People.outgoing

                    OutgoingRequestCard {}
                }
            }
            CardGrid {
                id: grid
                Layout.fillWidth: true
                minimum: 290
                maximum: 400
                gap: 14

                Repeater {
                    model: root.friends

                    FriendCard {
                        width: grid.cardWidth
                        onRemovalAsked: removeFriend.ask(modelData.handle, fullName)
                    }
                }
            }
            ColumnLayout {
                Layout.fillWidth: true
                Layout.maximumWidth: 520
                visible: Models.People.blocked.length > 0
                spacing: 8

                PlainLabel { text: qsTr("Blocked"); color: KodosiTheme.inkMuted; font.pixelSize: KodosiTheme.fontCallout; font.weight: Font.DemiBold }
                Repeater {
                    model: Models.People.blocked

                    BlockedCard { Layout.fillWidth: true }
                }
            }
            EmptyState {
                Layout.fillWidth: true
                Layout.topMargin: 30
                visible: root.friends.length === 0 && Models.People.incoming.length === 0
                title: qsTr("No friends yet")
                message: qsTr("Send your invite, or add a username above.")
            }
            Item { Layout.preferredHeight: 30 }
        }
    }
    Later {
        id: removeFriend

        property string username: ""
        property string fullName: ""

        function ask(handle: string, name: string): void {
            username = handle;
            fullName = name;
            (made() as Question).open();
        }

        sourceComponent: Question {
            destructive: true
            title: qsTr("Remove %1?").arg(removeFriend.fullName)
            message: qsTr("You stop sharing sessions with each other, and each of you leaves the projects that the other owns. Kodosi does not undo the commands that they already ran.")
            action: qsTr("Remove")

            onAccepted: Models.People.remove(removeFriend.username)
        }
    }
}
