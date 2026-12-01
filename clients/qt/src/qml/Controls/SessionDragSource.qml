import QtQuick

Item {
    id: root

    property string sessionId: ""

    z: -1
    Drag.dragType: Drag.Automatic
    Drag.supportedActions: Qt.MoveAction
    Drag.mimeData: ({ "application/x-kodosi-session": root.sessionId })
    Drag.active: handler.active

    DragHandler {
        id: handler
        target: null
    }
}
