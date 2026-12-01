import QtQuick

Item {
    id: root

    property string sessionId: ""
    // A drag from a row of the sidebar can also give the session another place in its list there.
    property bool inSidebar: false

    z: -1
    Drag.dragType: Drag.Automatic
    Drag.supportedActions: Qt.MoveAction
    Drag.mimeData: root.inSidebar
        ? { "application/x-kodosi-terminal": root.sessionId, "application/x-kodosi-sidebar-session": root.sessionId }
        : { "application/x-kodosi-terminal": root.sessionId }
    Drag.active: handler.active

    DragHandler {
        id: handler
        target: null
    }
}
