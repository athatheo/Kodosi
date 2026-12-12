import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

KIconButton {
    id: root

    property string message: ""
    property bool shown: true
    property bool copied: false
    readonly property bool showing: enabled && (shown || hovered || activeFocus)

    glyph: copied ? "check" : "copy"
    size: 24
    active: copied
    opacity: showing ? 1 : 0
    focusPolicy: Qt.TabFocus
    containmentMask: showing ? null : nowhere
    Accessible.id: objectName
    Accessible.name: qsTr("Copy")
    Accessible.description: copied ? qsTr("Copied") : ""
    ToolTip.text: copied ? qsTr("Copied") : qsTr("Copy")
    onMessageChanged: {
        if (copied) {
            settle.stop()
            copied = false
        }
    }
    onClicked: {
        Models.DesktopFiles.copyText(message)
        copied = true
        settle.restart()
    }

    Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionHover } }

    Timer {
        id: settle

        interval: 2000
        onTriggered: root.copied = false
    }
    QtObject {
        id: nowhere

        function contains(spot: point): bool {
            return false
        }
    }
}
