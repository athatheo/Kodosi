pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts

Item {
    id: root

    signal settingsRequested

    objectName: "dosi.panel"
    Accessible.role: Accessible.Pane
    Accessible.name: "Dosi"
    onVisibleChanged: {
        if (!visible)
            return
        arrive.play()
        Qt.callLater(composer.focusField)
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        DosiThread {
            Layout.fillWidth: true
            Layout.fillHeight: true
            listening: composer.focused
            opacity: arrive.progress
            transform: Arrive { id: arrive; delay: 120; rise: 8 }
            onSettingsRequested: root.settingsRequested()
        }
        DosiComposer {
            id: composer
            Layout.fillWidth: true
        }
    }
}
