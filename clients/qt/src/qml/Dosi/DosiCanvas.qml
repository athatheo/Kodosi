pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

Item {
    id: root

    readonly property var canvas: Models.Dosi.canvas
    readonly property string canvasId: canvas.id || ""

    objectName: "dosi.canvas.pane"

    Repeater {
        model: root.canvasId ? [root.canvasId] : []

        delegate: CanvasPanel {
            required property string modelData

            anchors.fill: parent
            sessionId: modelData
            session: root.canvasId === modelData ? root.canvas : ({})
            wide: true
            onHide: Models.DesktopState.dosiCanvasShown = false
        }
    }
}
