pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Item {
    id: root

    readonly property bool accountReady: Models.Account.signedIn && Models.Devices.localDeviceEnrolled
    readonly property bool selected: Models.Projects.selectedProjectId.length > 0
    readonly property string shownTerminal: project.terminalShown ? project.shownTerminal : ""

    signal inspectSessionRequested(string sessionId)
    signal shareSessionRequested(string sessionId)
    signal newTerminalRequested(string projectId)
    signal devicesRequested()

    function openCreate(): void {
        create.open();
    }

    objectName: "panel.projects"
    Accessible.id: objectName

    ProjectContent {
        id: project

        anchors.fill: parent
        visible: root.accountReady && root.selected
        onInspectSessionRequested: id => root.inspectSessionRequested(id)
        onShareSessionRequested: id => root.shareSessionRequested(id)
        onNewTerminalRequested: projectId => root.newTerminalRequested(projectId)
        onDevicesRequested: root.devicesRequested()
    }
    KPopover {
        id: create
        objectName: "project.create.popup"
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

        contentItem: ColumnLayout {
            spacing: 16

            RowLayout {
                spacing: 12
                ProjectSigil { key: name.text.trim().length > 0 ? name.text.trim() : "new"; size: 40 }
                PlainLabel { Layout.fillWidth: true; text: qsTr("New project"); font.pixelSize: KodosiTheme.fontTitle; font.weight: Font.DemiBold }
            }
            KTextField {
                id: name
                Layout.fillWidth: true
                placeholderText: qsTr("Project name")
                objectName: "project.create.name"
                Accessible.id: objectName
                onAccepted: {
                    if (submit.enabled)
                        submit.clicked();
                }
            }
            RowLayout {
                spacing: 8
                Item { Layout.fillWidth: true }
                KButton { text: qsTr("Cancel"); variant: KButton.Ghost; onClicked: create.close() }
                KButton {
                    id: submit
                    text: qsTr("Create project")
                    variant: KButton.Primary
                    working: Models.Projects.busy
                    enabled: name.text.trim().length > 0 && !Models.Projects.busy
                    objectName: "project.create"
                    Accessible.id: objectName
                    onClicked: Models.Projects.create(name.text)
                }
            }
        }
    }
    Connections {
        target: Models.Projects
        function onCreated(projectId: string) {
            name.clear();
            create.close();
        }
    }
}
