pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

// The pictures of a message, a waiting message, a tool call or the agent. Each keeps a frame of its
// shape on a well until it comes and then fades in, shows the sign of a picture when it cannot come
// or the chat never got its bytes, and opens in the viewer.
Flow {
    id: root

    property Models.SessionChat chat: null
    property var pictures: []
    // How the pictures lie: "message" (one fits a box, several are square tiles), "queue" (small
    // square tiles), "step" (a row of one height) or "shown" (each fits a large box).
    property string kind: "message"
    // The width at which the pictures wrap.
    property real room: 240
    property Look look: KodosiTheme.look
    readonly property bool squares: kind === "queue" || (kind === "message" && pictures.length > 1)
    readonly property real corner: kind === "queue" || kind === "step" ? KodosiTheme.radiusXs
        : squares ? KodosiTheme.radiusSm : KodosiTheme.radiusMd
    readonly property var frames: pictures.map(picture => root.frame(picture))

    signal opened(string name)

    // A picture shows whole within its box, no larger than its own pixels on this screen and no side
    // thinner than 24, and in a square while the chat does not know its size.
    function frame(picture: var): size {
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
    spacing: kind === "shown" ? 8 : kind === "step" ? 6 : 4
    visible: pictures.length > 0

    Repeater {
        model: Models.KeyedList { values: root.pictures }

        AbstractButton {
            id: tile

            required property var modelData
            readonly property string name: modelData.name || ""
            readonly property bool opens: name.length > 0
            readonly property size frame: root.frame(modelData)
            // Counts the times that the chat came whole again after the picture did not come, each a
            // new address that asks for the picture again.
            property int tries: 0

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
                visible: thumbnail.opacity < 1
                radius: root.corner
                look: root.look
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
                    // A picture is read once its place has its size.
                    source: tile.opens && root.chat && root.room > 0
                        ? "image://chat/%1/small/%2?corner=%3&try=%4".arg(root.chat.sessionId).arg(tile.name)
                        .arg(root.corner / Math.min(tile.width, tile.height)).arg(tile.tries) : ""
                    sourceSize: Qt.size(tile.width, tile.height)
                    asynchronous: true
                    // A picture that is read again at another size keeps showing until it comes.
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
