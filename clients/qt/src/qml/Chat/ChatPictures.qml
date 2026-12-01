pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

// The pictures of a message, a waiting message, a tool call or the agent. Each keeps a frame of its
// shape in the quiet fill while it comes, a picture that cannot come or whose bytes the chat never
// got shows the picture tile, and the others open in the viewer.
Flow {
    id: root

    property var pictures: []
    property string sessionId: ""
    // How the pictures lie: "message" (one fits a box, several are square tiles), "queue" (small
    // square tiles), "step" (a row of one height) or "shown" (each fits a large box).
    property string kind: "message"
    // The width at which the pictures wrap.
    property real room: 240
    property Look look: KodosiTheme.look
    property color fill: KodosiTheme.mix(look.accentSoft, look.ink, 0.1)
    readonly property real corner: kind === "queue" ? 5 : KodosiTheme.radiusMd
    readonly property var frames: pictures.map(picture => root.frame(picture))

    signal opened(string key)

    // A picture of an unknown size takes a square.
    function frame(picture: var): size {
        const width = picture.width || 0
        const height = picture.height || 0
        const known = width > 0 && height > 0
        if (root.kind === "queue")
            return Qt.size(22, 22)
        if (root.kind === "step")
            return Qt.size(known ? Math.max(24, Math.min(root.room, Math.round(60 * width / height))) : 60, 60)
        if (root.kind === "message" && root.pictures.length > 1)
            return Qt.size(88, 88)
        const box = root.kind === "shown" ? Qt.size(Math.min(320, root.room), 240) : Qt.size(Math.min(240, root.room), 180)
        if (!known)
            return Qt.size(Math.min(box.width, box.height), Math.min(box.width, box.height))
        const scale = Math.min(box.width / width, box.height / height, 1)
        return Qt.size(Math.max(24, Math.round(width * scale)), Math.max(24, Math.round(height * scale)))
    }

    // As wide as its widest row, so that a bubble keeps to its pictures.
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
    spacing: kind === "queue" ? 4 : 6
    visible: pictures.length > 0

    Repeater {
        model: Models.KeyedList { values: root.pictures }

        AbstractButton {
            id: tile

            required property var modelData
            readonly property string name: modelData.name || ""
            readonly property bool opens: name.length > 0
            readonly property size frame: root.frame(modelData)

            width: frame.width
            height: frame.height
            padding: 0
            // A click leaves the focus where it was, such as in the composer; Tab still reaches the picture.
            focusPolicy: opens ? Qt.TabFocus : Qt.NoFocus
            objectName: "chat.picture." + modelData.id
            Accessible.role: opens ? Accessible.Button : Accessible.Graphic
            Accessible.name: modelData.text || qsTr("Picture")
            onClicked: {
                if (tile.opens)
                    root.opened(tile.modelData.id)
            }

            background: Rectangle {
                visible: thumbnail.status !== Image.Ready
                radius: root.corner
                color: root.fill
            }
            contentItem: Item {
                KIcon {
                    anchors.centerIn: parent
                    visible: !tile.opens || thumbnail.status === Image.Error
                    width: Math.min(22, Math.round(Math.min(tile.width, tile.height) * 0.5))
                    height: width
                    name: "picture"
                    color: root.look.inkMuted
                }
                Image {
                    id: thumbnail

                    anchors.fill: parent
                    source: tile.opens && tile.width > 0 && tile.height > 0
                        ? "image://chat/%1/small/%2?corner=%3".arg(root.sessionId).arg(tile.name)
                            .arg(root.corner / Math.min(tile.width, tile.height))
                        : ""
                    sourceSize: Qt.size(tile.width, tile.height)
                    asynchronous: true
                    retainWhileLoading: true
                    smooth: true
                    Accessible.ignored: true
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
