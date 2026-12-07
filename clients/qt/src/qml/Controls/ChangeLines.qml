pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick

Item {
    id: root

    property var lines: []
    property bool more: false
    property Look look: KodosiTheme.look

    implicitHeight: column.implicitHeight + 20

    Well {
        anchors.fill: parent
        radius: KodosiTheme.radiusMd
        look: root.look
    }
    Column {
        id: column

        x: 10
        y: 10
        width: parent.width - 20

        Repeater {
            model: root.lines

            Rectangle {
                id: line

                required property var modelData
                readonly property color tone: modelData.sign === "added" ? root.look.ready
                    : modelData.sign === "removed" ? root.look.danger : root.look.inkFaint

                width: column.width
                height: words.implicitHeight
                color: modelData.sign === "added" ? root.look.readySoft
                    : modelData.sign === "removed" ? root.look.dangerSoft : "transparent"

                Row {
                    id: words

                    width: parent.width
                    spacing: 6
                    leftPadding: 4
                    rightPadding: 4

                    Text {
                        text: line.modelData.sign === "added" ? "+" : line.modelData.sign === "removed" ? "−" : " "
                        color: line.tone
                        font.family: "monospace"
                        font.pixelSize: KodosiTheme.fontCaption
                    }
                    Text {
                        width: line.width - 22
                        text: line.modelData.text
                        textFormat: Text.PlainText
                        color: root.look.ink
                        font.family: "monospace"
                        font.pixelSize: KodosiTheme.fontCaption
                        wrapMode: Text.WrapAnywhere
                        maximumLineCount: 4
                        elide: Text.ElideRight
                    }
                }
            }
        }
        Text {
            visible: root.more
            text: "…"
            color: root.look.inkFaint
            font.family: "monospace"
            font.pixelSize: KodosiTheme.fontCaption
        }
    }
}
