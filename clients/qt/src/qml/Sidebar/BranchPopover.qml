pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// Starts a session on a new branch of a folder.
KPopover {
    id: root

    property string directory: ""

    function openAt(item: Item, folder: string): void {
        const point = item.mapToItem(parent, item.width + 8, -14)
        x = point.x
        y = point.y
        directory = folder
        branchName.clear()
        Models.SessionActions.suggestBranch()
        open()
    }
    function start(): void {
        if (Models.SessionActions.createOnBranch(directory, branchName.text))
            close()
    }

    width: 280
    transformOrigin: Popup.TopLeft
    padding: 16
    focus: true
    onOpened: {
        branchName.selectAll()
        branchName.forceActiveFocus(Qt.PopupFocusReason)
    }
    Connections {
        target: Models.SessionActions

        function onBranchSuggested(branch: string): void {
            if (root.visible && branchName.length === 0) {
                branchName.text = branch
                branchName.selectAll()
            }
        }
    }
    contentItem: ColumnLayout {
        spacing: 10

        RowLayout {
            spacing: 8

            KIcon { size: KodosiTheme.scaled(15); name: "branch"; color: KodosiTheme.inkMuted }
            PlainLabel { text: qsTr("New branch"); font.pixelSize: KodosiTheme.fontHeadline; font.weight: Font.DemiBold }
        }
        KTextField {
            id: branchName

            Layout.fillWidth: true
            Accessible.name: qsTr("Branch name")
            placeholderText: qsTr("Branch name")
            onAccepted: root.start()
        }
        Caption {
            text: qsTr("The session starts in a separate folder for this branch.")
            wraps: true
        }
        KButton {
            Layout.fillWidth: true
            variant: KButton.Primary
            enabled: branchName.text.trim().length > 0
            text: qsTr("Start")
            onClicked: root.start()
        }
    }
}
