pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

Dialog {
    id: root

    property bool destructive: false
    /// Notes has its own window and modal overlay.
    property bool blocksMainWindow: true
    readonly property bool coversMain: blocksMainWindow && visible && modal
    /// The word on the key that agrees, where OK says too little.
    property string action: ""

    onAboutToShow: if (action.length > 0) standardButton(Dialog.Ok).text = action
    Component.onCompleted: Models.Windows.setModalVisible(root, coversMain)
    onCoversMainChanged: Models.Windows.setModalVisible(root, coversMain)
    Component.onDestruction: Models.Windows.setModalVisible(root, false)

    readonly property Connections dismissal: Connections {
        target: Models.Windows

        function onDialogsDismissed() {
            if (root.coversMain && (root.closePolicy & Popup.CloseOnEscape))
                root.reject()
        }
    }

    modal: true
    padding: 22
    topPadding: 8
    palette.base: KodosiTheme.well
    palette.button: KodosiTheme.raised
    palette.buttonText: KodosiTheme.ink
    palette.highlight: KodosiTheme.accent
    palette.highlightedText: KodosiTheme.accentInk
    palette.text: KodosiTheme.ink
    palette.window: KodosiTheme.lifted
    palette.windowText: KodosiTheme.ink
    parent: Overlay.overlay
    width: Math.min(implicitWidth, 440, parent ? parent.width - 32 : 440)
    x: parent ? (parent.width - width) / 2 : 0
    y: parent ? (parent.height - height) / 2 : 0

    Overlay.modal: Rectangle {
        color: KodosiTheme.dim
    }
    background: Raised {
        radius: KodosiTheme.radiusSheet
        fill: KodosiTheme.lifted
        elevation: 3
    }
    header: Item {
        implicitHeight: visible ? 52 + heading.implicitHeight * (heading.lineCount - 1) / Math.max(heading.lineCount, 1) : 0
        visible: root.title.length > 0

        PlainLabel {
            id: heading

            anchors.left: parent.left
            anchors.leftMargin: 22
            anchors.right: parent.right
            anchors.rightMargin: 22
            anchors.bottom: parent.bottom
            anchors.bottomMargin: 6
            wraps: true
            font.pixelSize: KodosiTheme.fontHeadline + 2
            font.weight: Font.DemiBold
            text: root.title
        }
    }
    footer: KDialogButtons {
        visible: count > 0
        destructive: root.destructive
    }
    enter: Transition {
        NumberAnimation { property: "opacity"; from: 0; to: 1; duration: KodosiTheme.motionHover; easing.type: Easing.BezierSpline; easing.bezierCurve: KodosiTheme.outCurve }
        NumberAnimation { property: "scale"; from: 0.96; to: 1; duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot }
    }
    exit: Transition {
        NumberAnimation { property: "opacity"; from: 1; to: 0; duration: KodosiTheme.motionHover; easing.type: Easing.BezierSpline; easing.bezierCurve: KodosiTheme.outCurve }
    }
}
