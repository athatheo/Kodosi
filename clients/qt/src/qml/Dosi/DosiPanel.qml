pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts

FocusScope {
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
            id: thread
            Layout.fillWidth: true
            Layout.fillHeight: true
            listening: composer.focused
            opacity: arrive.progress
            transform: Arrive { id: arrive; delay: 120; rise: 8 }
            onSettingsRequested: root.settingsRequested()
            onComposerRequested: {
                composer.focusField()
                composer.toEnd()
            }
        }
        Shortcut {
            sequence: "Ctrl+Shift+F"
            enabled: root.visible && root.activeFocus
            onActivated: thread.find()
        }
        DosiComposer {
            id: composer
            Layout.fillWidth: true
        }
    }
}
