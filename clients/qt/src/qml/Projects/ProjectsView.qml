pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Item {
    id: root

    readonly property bool accountReady: Models.Account.ready
    readonly property bool selected: Models.Projects.selectedProjectId.length > 0

    function openCreate(): void {
        create.open();
    }

    ProjectContent {
        id: project

        anchors.fill: parent
        visible: root.accountReady && root.selected
    }
    KPopover {
        id: create
        property string computer: ""
        property string folder: ""
        property string createdId: ""
        property string previous: ""
        readonly property var chosen: Models.Devices.computers.find(entry => entry.deviceId === create.computer)
        readonly property bool available: !computer || (Models.Account.online && !!chosen)

        modal: true
        focus: true
        parent: Overlay.overlay
        x: (parent.width - width) / 2
        y: (parent.height - height) / 2
        width: 380
        padding: 22
        radius: KodosiTheme.radiusSheet
        elevation: 3
        onOpened: name.forceActiveFocus()
        onClosed: {
            createdId = ""
            previous = ""
            folder = ""
            computer = ""
        }

        contentItem: ColumnLayout {
            spacing: 16

            RowLayout {
                spacing: 12
                ProjectSigil { key: name.text.trim().length > 0 ? name.text.trim() : "new"; size: 40 }
                PlainLabel { Layout.fillWidth: true; text: qsTr("New project"); font.pixelSize: KodosiTheme.fontTitle; font.weight: Font.DemiBold }
            }
            KTextField {
                id: name
                enabled: !create.createdId && !Models.Projects.creating
                Layout.fillWidth: true
                placeholderText: qsTr("Project name")
                onAccepted: {
                    if (submit.enabled)
                        submit.clicked();
                }
            }
            Flow {
                Layout.fillWidth: true
                enabled: !Models.Projects.creating
                spacing: 6

                LauncherComputer {
                    id: where

                    computer: create.computer
                    name: create.computer ? create.chosen?.label || create.computer.slice(0, 8) : qsTr("This computer")
                    offline: !create.available
                    look: KodosiTheme.terminalLook
                    onPicked: computer => {
                        if (computer !== create.computer)
                            create.folder = ""
                        create.computer = computer
                    }
                }
                LauncherFolderKey {
                    enabled: create.available
                    launcher: Models.Launcher.of(create.computer)
                    computer: create.computer
                    computerName: where.name
                    directory: create.folder
                    purpose: "project"
                    title: directory ? names.name(directory) : qsTr("Default folder")
                    Accessible.name: qsTr("Default folder")
                    onPicked: path => create.folder = path
                }
                KIconButton {
                    glyph: "close"
                    size: 26
                    visible: !!create.folder
                    Accessible.name: qsTr("Clear")
                    onClicked: create.folder = ""
                }
            }
            RowLayout {
                spacing: 8
                Item { Layout.fillWidth: true }
                KButton { text: qsTr("Cancel"); variant: KButton.Ghost; onClicked: create.close() }
                KButton {
                    id: submit
                    text: create.createdId ? qsTr("Try again") : qsTr("Create project")
                    variant: KButton.Primary
                    working: Models.Projects.creating
                    enabled: name.text.trim().length > 0 && !Models.Projects.creating && (!create.folder || create.available)
                    onClicked: {
                        if (create.createdId)
                            Models.Projects.finishCreation(create.createdId, create.computer, create.folder, create.previous)
                        else
                            Models.Projects.create(name.text, create.computer, create.folder)
                    }
                }
            }
        }
    }
    Connections {
        target: Models.DesktopFiles
        function onDirectoryPicked(purpose: string, path: string) {
            if (purpose === "project" && create.visible && !create.computer)
                create.folder = path
        }
    }
    Connections {
        target: Models.Projects
        function onFolderSaveFailed(projectId: string, computer: string) {
            if (create.visible) {
                create.createdId = projectId
                create.previous = computer
            }
        }
        function onCreated(projectId: string) {
            name.clear();
            create.close();
        }
    }
}
