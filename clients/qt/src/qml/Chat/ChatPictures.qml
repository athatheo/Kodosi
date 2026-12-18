pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

Flow {
    id: root

    property Models.SessionChat chat: null
    property var pictures: []
    property string kind: "message"
    property real room: 240
    property Look look: KodosiTheme.look
    readonly property bool squares: kind === "queue" || (kind === "message" && pictures.length > 1)
    readonly property bool preview: kind === "preview"
    readonly property var displayedPictures: preview ? pictures.slice(0, 3) : pictures
    readonly property real corner: kind === "queue" || kind === "step" || preview ? KodosiTheme.radiusXs
        : squares ? KodosiTheme.radiusSm : KodosiTheme.radiusMd
    readonly property var frames: displayedPictures.map((picture, index) => root.frame(picture, index))

    signal opened(string name)

    function frame(picture: var, index: int): size {
        if (root.preview) {
            if (index === 2)
                return Qt.size(Math.max(48, Math.ceil(count.advanceWidth) + 16), 56)
            const width = picture.height > 0 ? Math.round(56 * picture.width / picture.height) : 56
            return Qt.size(Math.max(48, Math.min(96, width)), 56)
        }
        if (root.squares)
            return root.kind === "queue" ? Qt.size(24, 24) : Qt.size(88, 88)
        const box = root.kind === "step" ? Qt.size(root.room, 60)
            : root.kind === "shown" ? Qt.size(Math.min(320, root.room), 240) : Qt.size(Math.min(240, root.room), 180)
        const width = (picture.width || 0) / Screen.devicePixelRatio
        const height = (picture.height || 0) / Screen.devicePixelRatio
        if (width <= 0 || height <= 0)
            return Qt.size(Math.min(box.width, box.height), Math.min(box.width, box.height))
        const fit = Math.min(1, box.width / width, box.height / height)
        return Qt.size(Math.max(24, Math.round(width * fit)), Math.max(24, Math.round(height * fit)))
    }

    width: {
        let widest = 0
        let row = 0
        for (const shape of root.frames) {
            const next = row > 0 ? row + root.spacing + shape.width : shape.width
            if (row > 0 && next > root.room) {
                widest = Math.max(widest, row)
                row = shape.width
            } else {
                row = next
            }
        }
        return Math.max(widest, row)
    }
    spacing: kind === "shown" ? 8 : kind === "step" || preview ? 6 : 4
    visible: pictures.length > 0

    TextMetrics {
        id: count

        text: root.preview && root.pictures.length > 2 ? "+" + (root.pictures.length - 2) : ""
        font.family: KodosiTheme.fontFamily
        font.pixelSize: KodosiTheme.fontCaption
    }

    Repeater {
        model: Models.KeyedList { values: root.displayedPictures }

        AbstractButton {
            id: tile

            required property var modelData
            required property int index
            readonly property string name: modelData.name || ""
            readonly property bool opens: name.length > 0
            readonly property bool more: root.preview && index === 2
            readonly property size frame: root.frame(modelData, index)
            property int tries: 0

            width: frame.width
            height: frame.height
            padding: 0
            hoverEnabled: true
            focusPolicy: opens ? Qt.TabFocus : Qt.NoFocus
            objectName: (root.preview ? "chat.preview." : "chat.picture.") + modelData.id
            Accessible.role: opens ? Accessible.Button : Accessible.Graphic
            Accessible.name: more ? qsTranslate("ChatPictureViewer", "Next picture") + " " + count.text
                : modelData.text || qsTr("Picture")
            ToolTip.visible: root.preview && hovered
            ToolTip.text: Accessible.name
            ToolTip.delay: Tip.delay
            onClicked: {
                if (tile.opens)
                    root.opened(tile.name)
            }

            Connections {
                function onRenewed() {
                    ++tile.tries
                }

                target: root.chat
                enabled: thumbnail.status === Image.Error
            }

            background: Well {
                visible: tile.more || thumbnail.opacity < 1
                radius: root.corner
                look: root.look
            }
            contentItem: Item {
                PlainLabel {
                    anchors.centerIn: parent
                    visible: tile.more
                    text: count.text
                    color: root.look.inkMuted
                    font: count.font
                }
                KIcon {
                    anchors.centerIn: parent
                    visible: !tile.more && (!tile.opens || thumbnail.status === Image.Error)
                    width: Math.min(22, Math.round(Math.min(tile.width, tile.height) * 0.5))
                    height: width
                    name: "picture"
                    color: root.look.inkMuted
                }
                Image {
                    id: thumbnail

                    anchors.fill: parent
                    visible: !tile.more
                    source: !tile.more && tile.opens && root.chat && root.room > 0
                        ? "image://chat/%1/small/%2?corner=%3&try=%4".arg(root.chat.sessionId).arg(tile.name)
                        .arg(root.corner / Math.min(tile.width, tile.height)).arg(tile.tries) : ""
                    sourceSize: Qt.size(tile.width, tile.height)
                    asynchronous: true
                    retainWhileLoading: true
                    opacity: implicitWidth > 0 ? 1 : 0
                    Accessible.ignored: true

                    Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade } }
                }
            }
            Rectangle {
                anchors.fill: parent
                anchors.margins: -2
                radius: root.corner + 2
                color: "transparent"
                border.width: tile.visualFocus ? 1.5 : 0
                border.color: root.look.accentStrong
            }
        }
    }
}
