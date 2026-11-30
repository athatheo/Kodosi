import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

// A key that copies words, and shows for a moment that it did. With `shown` false it waits for the
// pointer on its message.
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
    // A click leaves the focus where it was, such as in the composer; Tab still reaches the key.
    focusPolicy: Qt.TabFocus
    // While hidden, the key lets clicks and touches through to what is under it.
    containmentMask: showing ? null : nowhere
    Accessible.id: objectName
    Accessible.name: qsTr("Copy")
    Accessible.description: copied ? qsTr("Copied") : ""
    ToolTip.text: copied ? qsTr("Copied") : qsTr("Copy")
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
