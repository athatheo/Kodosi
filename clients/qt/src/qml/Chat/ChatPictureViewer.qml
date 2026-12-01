pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

// A picture of the chat over the dimmed window. It fits the window, zooms and moves, and the arrow
// keys and the keys at its sides go through all the pictures of the chat.
KPopover {
    id: root

    required property Models.SessionChat chat
    required property Look look
    // The picture shown, by its id in the chat's album.
    property string shown: ""
    // A waiting message's picture moves into the thread under another id, where the viewer follows it
    // by its name.
    property string shownName: ""
    readonly property int index: chat.album.findIndex(picture => picture.id === shown)
    readonly property var picture: index >= 0 ? chat.album[index] : null
    readonly property string name: picture ? picture.name : ""
    readonly property string caption: picture ? picture.text || "" : ""
    property real zoom: 1
    property real panX: 0
    property real panY: 0
    // The shape of a picture whose size the chat does not know, once a copy of it shows.
    property size loaded: Qt.size(0, 0)
    // The whole picture shows, which Copy and Save take.
    property bool whole: false
    property bool copied: false
    readonly property bool sized: picture !== null && picture.width > 0 && picture.height > 0
    readonly property size natural: sized ? Qt.size(picture.width, picture.height) : loaded
    // A picture shows no larger than it is, unless the chat does not know its size.
    readonly property real fitScale: natural.width > 0 && natural.height > 0
        ? Math.min(box.width / natural.width, box.height / natural.height, sized ? 1 : Infinity) : 0
    readonly property real fitWidth: fitScale > 0 ? natural.width * fitScale : Math.min(box.width, box.height, 240)
    readonly property real fitHeight: fitScale > 0 ? natural.height * fitScale : fitWidth
    readonly property real mostZoom: fitScale > 0 ? Math.max(4, 2 / fitScale) : 4
    readonly property real reachX: Math.max(0, (fitWidth * zoom - box.width) / 2)
    readonly property real reachY: Math.max(0, (fitHeight * zoom - box.height) / 2)
    readonly property rect frame: Qt.rect(box.x + (box.width - fitWidth * zoom) / 2 + root.clamp(panX, reachX),
        box.y + (box.height - fitHeight * zoom) / 2 + root.clamp(panY, reachY), fitWidth * zoom, fitHeight * zoom)

    function show(key: string): void {
        root.shown = key
        root.shownName = root.name
        if (root.picture)
            root.open()
    }
    function step(by: int): void {
        const next = root.chat.album[root.index + by]
        if (root.index < 0 || !next)
            return
        root.shown = next.id
        root.shownName = next.name
    }
    function clamp(value: real, reach: real): real {
        return Math.max(-reach, Math.min(reach, value))
    }
    // Zooms by `factor` about a point of the window, which stays under the pointer.
    function zoomAt(factor: real, x: real, y: real): void {
        const next = Math.max(1, Math.min(root.mostZoom, root.zoom * factor))
        if (next === root.zoom)
            return
        const ratio = next / root.zoom
        const centerX = box.x + box.width / 2
        const centerY = box.y + box.height / 2
        const fromX = root.frame.x + root.frame.width / 2
        const fromY = root.frame.y + root.frame.height / 2
        root.zoom = next
        root.panX = root.clamp(x - (x - fromX) * ratio - centerX, root.reachX)
        root.panY = root.clamp(y - (y - fromY) * ratio - centerY, root.reachY)
    }
    function inFrame(x: real, y: real): bool {
        return x >= root.frame.x && x <= root.frame.x + root.frame.width && y >= root.frame.y && y <= root.frame.y + root.frame.height
    }
    function zoomStep(factor: real): void {
        root.zoomAt(factor, box.x + box.width / 2, box.y + box.height / 2)
    }
    function pan(dx: real, dy: real): void {
        root.panX = root.clamp(root.panX + dx, root.reachX)
        root.panY = root.clamp(root.panY + dy, root.reachY)
    }
    function copy(): void {
        if (!root.whole)
            return
        Models.Chats.copyPicture(root.chat.sessionId, root.name)
        root.copied = true
        settle.restart()
        stage.Accessible.announce(qsTr("Copied"))
    }

    parent: Overlay.overlay
    x: 0
    y: 0
    width: parent ? parent.width : 0
    height: parent ? parent.height : 0
    modal: true
    // The viewer draws a deeper dim than a sheet's, behind a picture that holds the eye.
    dim: false
    focus: true
    closePolicy: Popup.CloseOnEscape
    objectName: "chat.picture.viewer"

    onShownChanged: {
        root.zoom = 1
        root.panX = 0
        root.panY = 0
        root.loaded = Qt.size(0, 0)
        root.whole = false
        root.copied = false
    }
    onIndexChanged: {
        if (root.index >= 0 || !root.visible)
            return
        const same = root.chat.album.find(picture => picture.name === root.shownName)
        if (same)
            root.shown = same.id
        else
            root.close()
    }
    onClosed: root.shown = ""

    background: Rectangle {
        color: KodosiTheme.alpha(root.look.shadow, 0.86)
    }
    enter: Transition {
        NumberAnimation { property: "opacity"; from: 0; to: 1; duration: KodosiTheme.motionFade; easing.type: Easing.BezierSpline; easing.bezierCurve: KodosiTheme.outCurve }
    }
    exit: Transition {
        NumberAnimation { property: "opacity"; from: 1; to: 0; duration: KodosiTheme.motionHover; easing.type: Easing.BezierSpline; easing.bezierCurve: KodosiTheme.outCurve }
    }

    contentItem: FocusScope {
        id: stage

        focus: true
        Accessible.role: Accessible.Dialog
        Accessible.name: root.caption || qsTr("Picture")
        Accessible.description: root.index >= 0
            ? qsTr("%1 of %2", "the place of a picture among the chat's pictures").arg(root.index + 1).arg(root.chat.album.length) : ""
        Keys.onLeftPressed: root.step(-1)
        Keys.onRightPressed: root.step(1)
        Keys.onPressed: event => {
            if (event.matches(StandardKey.ZoomIn) || event.key === Qt.Key_Plus || event.key === Qt.Key_Equal)
                root.zoomStep(1.5)
            else if (event.matches(StandardKey.ZoomOut) || event.key === Qt.Key_Minus)
                root.zoomStep(1 / 1.5)
            else if (event.key === Qt.Key_0)
                root.zoomStep(1 / root.zoom)
            else if (event.matches(StandardKey.Copy))
                root.copy()
            else
                return
            event.accepted = true
        }

        Timer {
            id: settle

            interval: 2000
            onTriggered: root.copied = false
        }
        Item {
            id: box

            anchors.fill: parent
            anchors.leftMargin: 76
            anchors.rightMargin: 76
            anchors.topMargin: 68
            anchors.bottomMargin: captionPill.visible ? captionPill.height + 36 : 68
        }
        Item {
            id: surface

            anchors.fill: parent

            // Only a tap on the dimmed window around the picture and its keys closes it.
            TapHandler {
                onTapped: point => {
                    if (stage.childAt(point.position.x, point.position.y) === surface)
                        root.close()
                }
                onDoubleTapped: point => {
                    if (root.inFrame(point.position.x, point.position.y))
                        root.zoomAt(root.zoom > 1 ? 1 / root.zoom : 2.5, point.position.x, point.position.y)
                }
            }
            DragHandler {
                target: null
                enabled: root.zoom > 1
                onTranslationChanged: delta => root.pan(delta.x, delta.y)
            }
            PinchHandler {
                target: null
                onScaleChanged: delta => root.zoomAt(delta, centroid.position.x, centroid.position.y)
                onTranslationChanged: delta => root.pan(delta.x, delta.y)
            }
            WheelHandler {
                id: zoomWheel

                // A touchpad's scroll moves a zoomed picture; a wheel, or Ctrl with either, zooms.
                onWheel: event => {
                    const pixels = event.pixelDelta
                    if ((pixels.x !== 0 || pixels.y !== 0) && root.zoom > 1 && !(event.modifiers & Qt.ControlModifier)) {
                        root.pan(pixels.x, pixels.y)
                        return
                    }
                    const steps = (event.angleDelta.y !== 0 ? event.angleDelta.y : pixels.y) / 120
                    root.zoomAt(Math.pow(1.25, steps), zoomWheel.point.position.x, zoomWheel.point.position.y)
                }
            }
        }
        Repeater {
            model: root.shown.length > 0 ? [root.shown] : []

            Item {
                id: view

                required property string modelData
                readonly property string name: (root.chat.album.find(picture => picture.id === view.modelData) || {}).name || ""
                // The full picture is read again larger as the picture zooms past each double.
                readonly property real detail: root.zoom <= 1 ? 1 : Math.pow(2, Math.ceil(Math.log2(root.zoom)))
                // The full picture keeps showing while it is read again at another size.
                property bool fullShown: false
                // The viewer sizes the frame of a picture that it goes to only after this view comes,
                // so the full picture waits a moment to be read once, at the size of its frame.
                property bool settled: false

                x: root.frame.x
                y: root.frame.y
                width: root.frame.width
                height: root.frame.height

                Timer {
                    interval: 0
                    running: true
                    onTriggered: view.settled = true
                }
                Rectangle {
                    anchors.fill: parent
                    visible: !view.fullShown && small.status !== Image.Ready
                    radius: KodosiTheme.radiusMd
                    color: KodosiTheme.mix(root.look.raised, root.look.ink, 0.06)

                    KIcon {
                        anchors.centerIn: parent
                        visible: small.status === Image.Error && full.status === Image.Error
                        width: 28
                        height: 28
                        name: "picture"
                        color: root.look.inkMuted
                    }
                }
                Image {
                    id: small

                    anchors.fill: parent
                    visible: !view.fullShown
                    source: view.name.length > 0 ? "image://chat/%1/small/%2".arg(root.chat.sessionId).arg(view.name) : ""
                    asynchronous: true
                    smooth: true
                    Accessible.ignored: true
                    onStatusChanged: {
                        if (status === Image.Ready && !root.sized)
                            root.loaded = Qt.size(implicitWidth, implicitHeight)
                    }
                }
                Image {
                    id: full

                    anchors.fill: parent
                    source: view.settled && view.name.length > 0 ? "image://chat/%1/full/%2".arg(root.chat.sessionId).arg(view.name) : ""
                    sourceSize: Qt.size(Math.round(root.fitWidth * view.detail), Math.round(root.fitHeight * view.detail))
                    asynchronous: true
                    retainWhileLoading: true
                    smooth: true
                    Accessible.ignored: true
                    onStatusChanged: {
                        if (status === Image.Loading)
                            return
                        view.fullShown = status === Image.Ready
                        root.whole = view.fullShown
                        if (view.fullShown && !root.sized && small.status !== Image.Ready)
                            root.loaded = Qt.size(implicitWidth, implicitHeight)
                    }
                }
            }
        }
        Raised {
            anchors.left: parent.left
            anchors.leftMargin: 16
            anchors.verticalCenter: box.verticalCenter
            width: 44
            height: 44
            radius: height / 2
            visible: root.chat.album.length > 1
            look: root.look
            fill: root.look.lifted
            elevation: 2

            KIconButton {
                anchors.centerIn: parent
                glyph: "chevron-left"
                size: 36
                enabled: root.index > 0
                terminalLook: root.look
                objectName: "chat.picture.previous"
                Accessible.name: qsTr("Previous picture")
                onClicked: root.step(-1)
            }
        }
        Raised {
            anchors.right: parent.right
            anchors.rightMargin: 16
            anchors.verticalCenter: box.verticalCenter
            width: 44
            height: 44
            radius: height / 2
            visible: root.chat.album.length > 1
            look: root.look
            fill: root.look.lifted
            elevation: 2

            KIconButton {
                anchors.centerIn: parent
                glyph: "chevron-right"
                size: 36
                enabled: root.index >= 0 && root.index < root.chat.album.length - 1
                terminalLook: root.look
                objectName: "chat.picture.next"
                Accessible.name: qsTr("Next picture")
                onClicked: root.step(1)
            }
        }
        Raised {
            anchors.top: parent.top
            anchors.right: parent.right
            anchors.margins: 16
            width: actions.implicitWidth + 8
            height: actions.implicitHeight + 8
            radius: height / 2
            look: root.look
            fill: root.look.lifted
            elevation: 2

            Row {
                id: actions

                anchors.centerIn: parent
                spacing: 2

                KIconButton {
                    glyph: root.copied ? "check" : "copy"
                    size: 32
                    active: root.copied
                    enabled: root.whole
                    terminalLook: root.look
                    objectName: "chat.picture.copy"
                    Accessible.name: qsTr("Copy picture")
                    Accessible.description: root.copied ? qsTr("Copied") : ""
                    ToolTip.text: root.copied ? qsTr("Copied") : qsTr("Copy picture")
                    onClicked: root.copy()
                }
                KIconButton {
                    glyph: "save"
                    size: 32
                    enabled: root.whole
                    terminalLook: root.look
                    objectName: "chat.picture.save"
                    Accessible.name: qsTr("Save picture…")
                    onClicked: Models.Chats.savePicture(root.chat.sessionId, root.name)
                }
                KIconButton {
                    glyph: "close"
                    size: 32
                    terminalLook: root.look
                    objectName: "chat.picture.close"
                    Accessible.name: qsTr("Close")
                    onClicked: root.close()
                }
            }
        }
        Raised {
            id: captionPill

            anchors.horizontalCenter: parent.horizontalCenter
            anchors.bottom: parent.bottom
            anchors.bottomMargin: 20
            width: Math.min(captionWords.implicitWidth + 28, Math.max(0, parent.width - 184))
            height: captionWords.height + 16
            visible: root.caption.length > 0
            radius: KodosiTheme.radiusLg
            look: root.look
            fill: root.look.lifted
            elevation: 2

            PlainLabel {
                id: captionWords

                x: 14
                y: 8
                width: parent.width - 28
                text: root.caption
                color: root.look.inkMuted
                font.pixelSize: KodosiTheme.fontFootnote
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.Wrap
                maximumLineCount: 3
                elide: Text.ElideRight
                Accessible.ignored: true
            }
        }
    }
}
