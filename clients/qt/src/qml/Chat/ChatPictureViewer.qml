pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

KPopover {
    id: root

    required property Models.SessionChat chat
    required property Look look
    property string shown: ""
    property var held: null
    readonly property int index: shown.length > 0 ? chat.album.findIndex(picture => picture.name === shown) : -1
    readonly property var picture: index >= 0 ? chat.album[index] : held
    readonly property int count: index >= 0 ? chat.album.length : 1
    readonly property string caption: picture ? picture.text || "" : ""
    property real zoom: 1
    property real panX: 0
    property real panY: 0
    property size loaded: Qt.size(0, 0)
    property bool whole: false
    property bool copied: false
    readonly property bool sized: picture !== null && picture.width > 0 && picture.height > 0
    readonly property size natural: sized ? Qt.size(picture.width / stage.pixelRatio, picture.height / stage.pixelRatio) : loaded
    readonly property real fitScale: natural.width > 0 && natural.height > 0
        ? Math.min(box.width / natural.width, box.height / natural.height, sized ? 2 : Infinity) : 0
    readonly property real fitWidth: fitScale > 0 ? natural.width * fitScale : Math.min(box.width, box.height) / 2
    readonly property real fitHeight: fitScale > 0 ? natural.height * fitScale : fitWidth
    readonly property real mostZoom: fitScale > 0 ? Math.max(4, 2 / fitScale) : 4
    readonly property real reachX: Math.max(0, (fitWidth * zoom - box.width) / 2)
    readonly property real reachY: Math.max(0, (fitHeight * zoom - box.height) / 2)
    readonly property rect frame: Qt.rect(box.x + (box.width - fitWidth * zoom) / 2 + root.clamp(panX, reachX),
        box.y + (box.height - fitHeight * zoom) / 2 + root.clamp(panY, reachY), fitWidth * zoom, fitHeight * zoom)

    function show(name: string): void {
        root.held = root.chat.album.find(picture => picture.name === name) || null
        root.shown = name
        if (root.held)
            root.open()
    }
    function step(by: int): void {
        const next = root.index >= 0 ? root.chat.album[root.index + by] : undefined
        if (!next)
            return
        root.held = next
        root.shown = next.name
    }
    function clamp(value: real, reach: real): real {
        return Math.max(-reach, Math.min(reach, value))
    }
    function zoomAt(factor: real, x: real, y: real, glides: bool): void {
        glide.stop()
        const next = Math.max(1, Math.min(root.mostZoom, root.zoom * factor))
        if (next === root.zoom)
            return
        const ratio = next / root.zoom
        const reachX = Math.max(0, (root.fitWidth * next - box.width) / 2)
        const reachY = Math.max(0, (root.fitHeight * next - box.height) / 2)
        const panX = root.clamp(x - (x - root.frame.x - root.frame.width / 2) * ratio - box.x - box.width / 2, reachX)
        const panY = root.clamp(y - (y - root.frame.y - root.frame.height / 2) * ratio - box.y - box.height / 2, reachY)
        if (glides) {
            glideZoom.to = next
            glidePanX.to = panX
            glidePanY.to = panY
            glide.start()
        } else {
            root.zoom = next
            root.panX = panX
            root.panY = panY
        }
    }
    function zoomStep(factor: real): void {
        root.zoomAt(factor, box.x + box.width / 2, box.y + box.height / 2, true)
    }
    function inFrame(x: real, y: real): bool {
        return x >= root.frame.x && x <= root.frame.x + root.frame.width && y >= root.frame.y && y <= root.frame.y + root.frame.height
    }
    function pan(dx: real, dy: real): void {
        glide.stop()
        root.panX = root.clamp(root.panX + dx, root.reachX)
        root.panY = root.clamp(root.panY + dy, root.reachY)
    }
    function copy(): void {
        if (!root.whole)
            return
        Models.Chats.copyPicture(root.chat.sessionId, root.shown)
        root.copied = true
        copiedFor.restart()
        stage.Accessible.announce(qsTr("Copied"))
    }

    parent: Overlay.overlay
    x: 0
    y: 0
    width: parent ? parent.width : 0
    height: parent ? parent.height : 0
    modal: true
    focus: true
    closePolicy: Popup.CloseOnEscape
    objectName: "chat.picture.viewer"
    background: null

    onShownChanged: {
        glide.stop()
        root.zoom = 1
        root.panX = 0
        root.panY = 0
        root.loaded = Qt.size(0, 0)
        root.whole = false
        root.copied = false
    }
    onChatChanged: root.close()
    onClosed: root.shown = ""

    contentItem: FocusScope {
        id: stage

        readonly property real pixelRatio: Screen.devicePixelRatio

        focus: true
        Accessible.role: Accessible.Dialog
        Accessible.name: root.caption || qsTr("Picture")
        Accessible.description: root.count > 1 ? place.text : ""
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
            id: copiedFor

            interval: 2000
            onTriggered: root.copied = false
        }
        ParallelAnimation {
            id: glide

            NumberAnimation { id: glideZoom; target: root; property: "zoom"; duration: KodosiTheme.motionSpring; easing.type: Easing.OutCubic }
            NumberAnimation { id: glidePanX; target: root; property: "panX"; duration: KodosiTheme.motionSpring; easing.type: Easing.OutCubic }
            NumberAnimation { id: glidePanY; target: root; property: "panY"; duration: KodosiTheme.motionSpring; easing.type: Easing.OutCubic }
        }
        Item {
            id: box

            anchors.fill: parent
            anchors.leftMargin: root.count > 1 ? 76 : 28
            anchors.rightMargin: root.count > 1 ? 76 : 28
            anchors.topMargin: 68
            anchors.bottomMargin: 28 + (root.caption.length > 0 ? captionPill.height : 0)
        }
        Item {
            id: surface

            anchors.fill: parent

            TapHandler {
                onTapped: point => {
                    if (stage.childAt(point.position.x, point.position.y) === surface)
                        root.close()
                }
                onDoubleTapped: point => {
                    if (root.inFrame(point.position.x, point.position.y))
                        root.zoomAt(root.zoom > 1 ? 1 / root.zoom : 2.5, point.position.x, point.position.y, true)
                }
            }
            DragHandler {
                target: null
                enabled: root.zoom > 1
                cursorShape: Qt.ClosedHandCursor
                onTranslationChanged: delta => root.pan(delta.x, delta.y)
            }
            PinchHandler {
                target: null
                onScaleChanged: delta => root.zoomAt(delta, centroid.position.x, centroid.position.y, false)
                onTranslationChanged: delta => root.pan(delta.x, delta.y)
            }
            WheelHandler {
                id: scrolling

                onWheel: event => {
                    if (event.modifiers & Qt.ControlModifier)
                        root.zoomAt(Math.pow(1.25, (event.angleDelta.y || event.pixelDelta.y) / 120), scrolling.point.position.x,
                            scrolling.point.position.y, false)
                    else if (event.pixelDelta.x !== 0 || event.pixelDelta.y !== 0)
                        root.pan(event.pixelDelta.x, event.pixelDelta.y)
                    else
                        root.pan(event.angleDelta.x / 2, event.angleDelta.y / 2)
                }
            }
        }
        Repeater {
            model: root.shown.length > 0 ? [root.shown] : []

            Item {
                id: view

                required property string modelData
                readonly property real detail: root.zoom <= 1 ? 1 : Math.pow(2, Math.ceil(Math.log2(root.zoom)))
                readonly property size fit: Qt.size(Math.round(root.fitWidth), Math.round(root.fitHeight))
                property var reading: null
                property bool fullShown: false

                x: root.frame.x
                y: root.frame.y
                width: root.frame.width
                height: root.frame.height
                onFitChanged: reread.restart()
                onDetailChanged: reread.restart()

                Timer {
                    id: reread

                    interval: view.reading ? 150 : 0
                    running: true
                    onTriggered: {
                        const width = view.fit.width
                        const height = view.fit.height
                        if (width > 0 && height > 0)
                            view.reading = { width: width, height: height, detail: view.detail,
                                corner: root.sized ? "?corner=" + KodosiTheme.radiusMd / Math.min(width, height) : "" }
                    }
                }
                HoverHandler {
                    cursorShape: root.zoom > 1 ? Qt.OpenHandCursor : Qt.ArrowCursor
                }
                Raised {
                    anchors.fill: parent
                    radius: KodosiTheme.radiusMd
                    look: root.look
                    fill: root.look.surface
                    elevation: 3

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
                    visible: full.opacity < 1
                    source: view.reading ? "image://chat/%1/small/%2%3".arg(root.chat.sessionId).arg(view.modelData).arg(view.reading.corner) : ""
                    sourceSize: view.reading ? Qt.size(view.reading.width, view.reading.height) : Qt.size(0, 0)
                    asynchronous: true
                    retainWhileLoading: true
                    Accessible.ignored: true
                    onStatusChanged: {
                        if (status === Image.Ready && !root.sized && root.loaded.width === 0)
                            root.loaded = Qt.size(implicitWidth, implicitHeight)
                    }
                }
                Image {
                    id: full

                    anchors.fill: parent
                    opacity: view.fullShown ? 1 : 0
                    source: view.reading ? "image://chat/%1/full/%2%3".arg(root.chat.sessionId).arg(view.modelData).arg(view.reading.corner) : ""
                    sourceSize: view.reading
                        ? Qt.size(view.reading.width * view.reading.detail, view.reading.height * view.reading.detail) : Qt.size(0, 0)
                    asynchronous: true
                    retainWhileLoading: true
                    Accessible.ignored: true
                    onStatusChanged: {
                        if (status === Image.Loading)
                            return
                        view.fullShown = status === Image.Ready
                        root.whole = view.fullShown
                    }

                    Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade } }
                }
            }
        }
        Raised {
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.top: parent.top
            anchors.topMargin: 16
            width: place.implicitWidth + 28
            height: 40
            radius: height / 2
            visible: root.count > 1
            look: root.look
            fill: root.look.lifted
            elevation: 2

            PlainLabel {
                id: place

                anchors.centerIn: parent
                text: qsTr("%1 of %2", "the place of a picture among the chat's pictures").arg(root.index + 1).arg(root.count)
                color: root.look.inkMuted
                font.pixelSize: KodosiTheme.fontFootnote
                font.features: { "tnum": 1 }
                Accessible.ignored: true
            }
        }
        Row {
            anchors.top: parent.top
            anchors.right: parent.right
            anchors.margins: 16
            spacing: 8

            Raised {
                width: actions.implicitWidth + 8
                height: 40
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
                        onClicked: Models.Chats.savePicture(root.chat.sessionId, root.shown)
                    }
                }
            }
            Raised {
                width: 40
                height: 40
                radius: height / 2
                look: root.look
                fill: root.look.lifted
                elevation: 2

                KIconButton {
                    anchors.centerIn: parent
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
            anchors.left: parent.left
            anchors.leftMargin: 16
            anchors.verticalCenter: box.verticalCenter
            width: 44
            height: 44
            radius: height / 2
            visible: root.count > 1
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
            visible: root.count > 1
            look: root.look
            fill: root.look.lifted
            elevation: 2

            KIconButton {
                anchors.centerIn: parent
                glyph: "chevron-right"
                size: 36
                enabled: root.index >= 0 && root.index < root.count - 1
                terminalLook: root.look
                objectName: "chat.picture.next"
                Accessible.name: qsTr("Next picture")
                onClicked: root.step(1)
            }
        }
        Raised {
            id: captionPill

            x: (parent.width - width) / 2
            y: box.y + (box.height + root.fitHeight) / 2 + 12
            width: Math.min(captionWords.implicitWidth + 24, 560, parent.width - 32)
            height: captionWords.height + 16
            opacity: root.zoom > 1 ? 0 : 1
            visible: root.caption.length > 0 && opacity > 0
            radius: KodosiTheme.radiusMd
            look: root.look
            fill: root.look.lifted
            elevation: 2

            Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade } }

            PlainLabel {
                id: captionWords

                x: 12
                y: 8
                width: parent.width - 24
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
