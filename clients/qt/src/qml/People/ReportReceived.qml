pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick

/// A brief confirmation in the same window as the report.
KPopover {
    id: root

    x: parent ? (parent.width - width) / 2 : 0
    y: KodosiTheme.scaled(48)
    padding: KodosiTheme.scaled(12)
    modal: false
    focus: false
    onOpened: confirmation.Accessible.announce(confirmation.text)
    Timer {
        running: root.opened
        interval: 6000
        onTriggered: root.close()
    }
    contentItem: Row {
        spacing: 4

        KIcon {
            anchors.verticalCenter: parent.verticalCenter
            size: KodosiTheme.scaled(12)
            name: "check"
            color: KodosiTheme.ready
        }
        Footnote {
            id: confirmation
            anchors.verticalCenter: parent.verticalCenter
            text: qsTr("Kodosi got your report.")
            color: KodosiTheme.ready
        }
    }
}
