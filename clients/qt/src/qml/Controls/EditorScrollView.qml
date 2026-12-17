import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic

KScrollView {
    id: root

    required property TextArea editor
    property KScrollView page: null

    contentWidth: availableWidth
    implicitHeight: Math.min(180, Math.ceil(editor.implicitHeight))

    // TextArea keeps its caret inside this view, not inside the surrounding page.
    function reveal(): void {
        if (page && visible && editor.activeFocus)
            (page.contentItem as Flickable).positionViewAtChild(root, Flickable.Contain)
    }

    onHeightChanged: if (page) Qt.callLater(reveal)
    Connections {
        target: root.page
        function onHeightChanged(): void { Qt.callLater(root.reveal) }
    }
    Connections {
        target: root.editor
        enabled: root.page !== null
        function onActiveFocusChanged(): void { Qt.callLater(root.reveal) }
        function onCursorPositionChanged(): void { Qt.callLater(root.reveal) }
    }
}
