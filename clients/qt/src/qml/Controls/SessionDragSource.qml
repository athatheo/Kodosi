import QtQuick

Item {
    id: root

    property string sessionId: ""
    property bool inSidebar: false

    z: -1
    Drag.dragType: Drag.Automatic
    Drag.supportedActions: Qt.MoveAction
    Drag.mimeData: root.inSidebar
        ? { "application/x-kodosi-session": root.sessionId, "application/x-kodosi-sidebar-session": root.sessionId }
        : { "application/x-kodosi-session": root.sessionId }
    Drag.active: handler.active

    DragHandler {
        id: handler
        target: null
    }
}
