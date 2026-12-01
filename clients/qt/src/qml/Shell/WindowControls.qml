import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic

Row {
    id: root

    readonly property var host: Window.window
    readonly property bool maximized: host !== null && host.visibility === Window.Maximized

    component Control: KIconButton {
        required property string label

        activeFocusOnTab: false
        focusPolicy: Qt.NoFocus
        Accessible.id: objectName
        Accessible.name: label
        ToolTip.visible: hovered
        ToolTip.text: label
        ToolTip.delay: Tip.delay
    }

    spacing: 4

    Control {
        glyph: "minimize"
        label: qsTr("Minimize")
        objectName: "window.minimize"
        onClicked: root.host.showMinimized()
    }
    Control {
        glyph: root.maximized ? "restore" : "maximize"
        label: root.maximized ? qsTr("Restore") : qsTr("Maximize")
        objectName: "window.maximize"
        onClicked: root.maximized ? root.host.showNormal() : root.host.showMaximized()
    }
    Control {
        glyph: "close"
        label: qsTr("Close")
        destructive: true
        objectName: "window.close"
        onClicked: root.host.close()
    }
}
