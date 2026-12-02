pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic

Item {
    id: root

    property string title: ""
    property string autoWords: ""
    property var options: []
    property string current: ""
    property bool bars: false
    property string hovered: ""
    readonly property int chosen: options.findIndex(entry => entry.id === current)
    readonly property var shown: options.find(entry => entry.id === (hovered.length > 0 ? hovered : current)) ?? null
    readonly property Item currentItem: segments.count > chosen + 1 ? segments.itemAt(chosen + 1) : null
    readonly property bool anyCostsMore: options.some(entry => entry.costsMore === true)
    readonly property bool shownCostsMore: shown !== null && shown.costsMore === true

    readonly property real autoWidth: Math.ceil(autoMetrics.advanceWidth) + 20

    signal picked(string id)

    implicitWidth: 290
    implicitHeight: anyCostsMore ? note.y + note.implicitHeight + 12 : 76
    Accessible.role: Accessible.Grouping
    Accessible.name: title

    TextMetrics {
        id: autoMetrics
        text: qsTr("Auto")
        font.family: KodosiTheme.fontFamily
        font.pixelSize: KodosiTheme.fontCaption
        font.weight: Font.DemiBold
    }
    PlainLabel {
        x: 14
        y: 10
        text: root.title
        color: KodosiTheme.inkFaint
        font.pixelSize: KodosiTheme.fontCaption
        font.weight: Font.Medium
    }
    PlainLabel {
        anchors.right: parent.right
        anchors.rightMargin: 14
        y: 9
        text: root.shown ? root.shown.label : root.autoWords
        color: KodosiTheme.inkMuted
        font.pixelSize: KodosiTheme.fontFootnote
        font.weight: Font.Medium
    }
    Item {
        id: track

        x: 14
        y: 34
        width: root.width - 28
        height: 32

        Well {
            anchors.fill: parent
            radius: height / 2
        }
        Raised {
            visible: root.currentItem !== null
            x: root.currentItem ? 3 + root.currentItem.x : 3
            y: 3
            width: root.currentItem ? root.currentItem.width : 0
            height: parent.height - 6
            radius: height / 2

            Behavior on x { NumberAnimation { duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot } }
            Behavior on width { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
        }
        Row {
            x: 3
            y: 3
            height: parent.height - 6

            Repeater {
                id: segments

                model: [{ id: "", label: qsTr("Auto") }].concat(root.options)

                AbstractButton {
                    id: segment

                    required property var modelData
                    required property int index
                    readonly property bool auto: index === 0
                    readonly property bool selected: modelData.id === root.current
                    readonly property string mark: auto ? "\u0000" : modelData.id

                    width: auto ? root.autoWidth : (track.width - 6 - root.autoWidth) / Math.max(root.options.length, 1)
                    height: parent.height
                    hoverEnabled: true
                    activeFocusOnTab: true
                    scale: pressed ? 0.95 : 1
                    objectName: root.objectName + "." + (auto ? "menu.default" : modelData.id)
                    Accessible.id: objectName
                    Accessible.name: modelData.label
                    Accessible.description: modelData.costsMore === true ? qsTr("Costs more with this model.") : ""
                    Accessible.role: Accessible.RadioButton
                    Accessible.checked: selected
                    ToolTip.visible: root.bars && hovered && !auto
                    ToolTip.text: modelData.label
                    ToolTip.delay: Tip.delay

                    Behavior on scale { NumberAnimation { duration: KodosiTheme.motionHover; easing.type: Easing.OutCubic } }

                    onHoveredChanged: {
                        if (hovered)
                            root.hovered = mark
                        else if (root.hovered === mark)
                            root.hovered = ""
                    }
                    onClicked: root.picked(modelData.id)

                    contentItem: Item {
                        PlainLabel {
                            anchors.fill: parent
                            visible: segment.auto || !root.bars
                            horizontalAlignment: Text.AlignHCenter
                            verticalAlignment: Text.AlignVCenter
                            text: segment.modelData.label
                            color: segment.selected ? KodosiTheme.ink : KodosiTheme.inkMuted
                            font.pixelSize: KodosiTheme.fontCaption
                            font.weight: Font.DemiBold
                            elide: Text.ElideRight
                        }
                        Rectangle {
                            anchors.horizontalCenter: parent.horizontalCenter
                            anchors.bottom: parent.bottom
                            anchors.bottomMargin: 6
                            visible: root.bars && !segment.auto
                            width: 6
                            height: 5 + 11 * (segment.index - 1) / Math.max(root.options.length - 1, 1)
                            radius: 1.5
                            color: segment.index - 1 <= root.chosen ? KodosiTheme.accent : KodosiTheme.alpha(KodosiTheme.ink, 0.22)

                            Behavior on color { ColorAnimation { duration: KodosiTheme.motionSnappy } }
                        }
                    }
                    background: Rectangle {
                        radius: height / 2
                        color: "transparent"
                        border.width: segment.visualFocus ? 1.5 : 0
                        border.color: KodosiTheme.accentStrong
                    }
                }
            }
        }
    }
    PlainLabel {
        id: note

        x: 14
        y: track.y + track.height + 8
        width: root.width - 28
        visible: root.anyCostsMore
        opacity: root.shownCostsMore ? 1 : 0
        text: qsTr("Costs more with this model.")
        color: KodosiTheme.inkMuted
        font.pixelSize: KodosiTheme.fontFootnote
        wrapMode: Text.WordWrap
        Accessible.ignored: !root.shownCostsMore

        Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionHover } }
    }
}
