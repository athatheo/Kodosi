pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// You and your devices.
ColumnLayout {
    id: root

    readonly property var ownedProjects: Models.Projects.projects
        .filter(project => project.ownerUserId === Models.Account.userId)
        .map(project => project.name)

    /// The saved sign-in waits for something, and says for what.
    readonly property bool waits: Models.Account.step === "restoring" && Models.Account.message.length > 0
    readonly property var deletion: Models.Account.state.deletion

    spacing: 18

    Connections {
        function onDeletionPageReady(page: string) {
            Models.DesktopFiles.openWebUrl(page);
        }

        target: Models.Account
    }

    ListGroup {
        Layout.fillWidth: true
        footer: {
            const folder = Models.Account.state.credentialFolder;
            switch (Models.Account.state.credentialStore) {
            case "keychain":
                return qsTr("Kodosi keeps your sign-in in the system keychain.");
            case "privateFile":
                return qsTr("Kodosi keeps your sign-in in private files in %1.").arg(folder);
            case "protectedFile":
                return qsTr("Kodosi keeps your sign-in in files that Windows protects for you, in %1.").arg(folder);
            default:
                return "";
            }
        }

        ListRow {
            title: Models.Account.signedIn ? Identity.selfName : root.waits ? qsTr("Signing in again") : qsTr("Not signed in")
            subtitle: Models.Account.signedIn ? qsTr("Signed in")
                : Models.Account.message.length > 0 ? Models.Account.message : qsTr("Your sessions work without an account.")
            leading: Item {
                implicitWidth: 32
                implicitHeight: 32
                PersonAvatar { visible: Models.Account.signedIn; name: Identity.selfName; isSelf: true; size: 32 }
                IconTile { visible: !Models.Account.signedIn; iconName: "person.fill"; tint: KodosiTheme.tileGraphite; size: 32 }
            }

            KButton {
                variant: Models.Account.signedIn ? KButton.Secondary : KButton.Primary
                enabled: root.waits || !Models.Account.signingIn
                working: Models.Account.signingIn && !root.waits
                text: Models.Account.signedIn ? qsTr("Sign out…") : root.waits ? qsTr("Try again")
                    : Models.Account.signingIn ? qsTr("Signing in…") : qsTr("Sign in")

                onClicked: {
                    if (Models.Account.signedIn)
                        Ask.signOut();
                    else if (root.waits)
                        Models.Account.retryConnection();
                    else
                        Ask.signIn();
                }
            }
        }
    }
    DeviceSettings {
        Layout.fillWidth: true
        visible: Models.Account.signedIn
    }
    ListGroup {
        Layout.fillWidth: true
        visible: Models.Account.signedIn

        ListRow {
            title: !!root.deletion ? qsTr("Confirm the deletion in your browser") : qsTr("Delete your account")
            subtitle: !!root.deletion
                ? qsTr("Kodosi waits for your confirmation on the page.")
                : qsTr("Removes your account, devices and friends.")

            KButton {
                compact: true
                visible: !root.deletion
                variant: KButton.Danger
                text: qsTr("Delete…")

                onClicked: (deleteConfirmation.made() as Question).open()
            }
            KButton {
                compact: true
                visible: !!root.deletion
                variant: KButton.Secondary
                text: qsTr("Open the page")

                onClicked: Models.DesktopFiles.openWebUrl(root.deletion.page)
            }
            KButton {
                compact: true
                visible: !!root.deletion
                variant: KButton.Ghost
                text: qsTr("Cancel")

                onClicked: Models.Account.cancelDeletion()
            }
        }
    }
    Later {
        id: deleteConfirmation
        sourceComponent: Question {
            destructive: true
            title: qsTr("Delete your Kodosi account?")
            message: [qsTr("Kodosi deletes your devices, friends and sharing. Your messages in other people’s projects are deleted. Shared tasks and repository links stay.")]
                .concat(root.ownedProjects.length > 0
                    ? [qsTr("These projects close for everyone in them: %1.").arg(root.ownedProjects.join(", "))]
                    : [])
                .concat([qsTr("Your notes stay on your devices. Kodosi deletes the copy on its server."),
                    qsTr("The sessions on this computer keep running. You cannot undo this.")])
                .join("\n\n")
            action: qsTr("Delete Account")

            onAccepted: Models.Account.deleteAccount()
        }
    }
}
