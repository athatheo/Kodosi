pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick

// What goes with a message: a tile for each picture and a chip with its name for each other file,
// in rows no wider than `widest`.
Flow {
    id: root

    property int pictures: 0
    property var files: []
    property real size: 26
    property real widest: Number.POSITIVE_INFINITY
    property Look look: KodosiTheme.look
    // A chip holds words, so it grows with the text size.
    readonly property real side: KodosiTheme.scaled(size)
    readonly property real gap: Math.round(side * 0.22)
    readonly property real mark: Math.round(side * 0.56)
    readonly property color well: KodosiTheme.mix(look.accentSoft, look.ink, 0.1)

    function chipWidth(name: string): real {
        return Math.min(root.widest, Math.ceil(root.gap * 3 + root.mark + Math.min(names.advanceWidth(name), root.side * 6)))
    }

    width: Math.max(0, Math.min(root.widest, root.files.reduce((sum, name) => sum + root.gap + root.chipWidth(name),
        root.pictures * (root.size + root.gap) - root.gap)))
    spacing: gap
    visible: pictures > 0 || files.length > 0

    FontMetrics {
        id: names

        font.pixelSize: root.size >= 20 ? KodosiTheme.fontFootnote : KodosiTheme.fontCaption2
    }
    Repeater {
        model: root.pictures

        Rectangle {
            width: root.size
            height: root.size
            radius: Math.round(root.size * 0.28)
            color: root.well
            Accessible.role: Accessible.Graphic
            Accessible.name: qsTr("Picture")

            KIcon {
                anchors.centerIn: parent
                width: Math.round(root.size * 0.56)
                height: width
                name: "picture"
                color: root.look.inkMuted
            }
        }
    }
    Repeater {
        model: root.files

        Rectangle {
            id: chip

            required property string modelData

            width: root.chipWidth(chip.modelData)
            height: root.side
            radius: Math.round(root.side * 0.28)
            color: root.well
            Accessible.role: Accessible.StaticText
            Accessible.name: chip.modelData

            KIcon {
                id: chipMark

                x: root.gap
                anchors.verticalCenter: parent.verticalCenter
                width: root.mark
                height: width
                name: "doc"
                color: root.look.inkMuted
            }
            PlainLabel {
                anchors.left: chipMark.right
                anchors.leftMargin: root.gap
                anchors.right: parent.right
                anchors.rightMargin: root.gap
                anchors.verticalCenter: parent.verticalCenter
                text: chip.modelData
                color: root.look.ink
                font: names.font
                elide: Text.ElideMiddle
                Accessible.ignored: true
            }
        }
    }
}
