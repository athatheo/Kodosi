pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

Item {
    id: root

    readonly property var canvas: Models.Dosi.canvas

    objectName: "dosi.canvas.pane"

    Loader {
        anchors.fill: parent
        active: !!root.canvas.id

        sourceComponent: CanvasPanel {
            sessionId: root.canvas.id
            session: root.canvas
            wide: true
            onHide: Models.DesktopState.dosiCanvasShown = false
        }
    }
}
