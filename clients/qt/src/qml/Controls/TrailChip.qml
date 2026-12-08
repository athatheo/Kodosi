pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Templates as T

T.AbstractButton {
    id: chip

    property Look look: KodosiTheme.look
    property bool active: false
    property bool caution: false
    property bool dot: false
    property string iconName: ""
    property bool readyIcon: false
    property string added: ""
    property string removed: ""

    implicitWidth: chipRow.implicitWidth + 20
    implicitHeight: KodosiTheme.scaled(26)
    hoverEnabled: true
    activeFocusOnTab: true
    background: Raised {
        radius: height / 2
        look: chip.look
        fill: chip.active || chip.hovered ? chip.look.lifted : chip.look.raised

        Rectangle {
            anchors.fill: parent
            radius: parent.radius
            color: "transparent"
            border.width: chip.visualFocus ? 1.5 : 0
            border.color: chip.look.accentStrong
        }
    }
    contentItem: Row {
        id: chipRow
        anchors.centerIn: parent
        spacing: 5

        Rectangle {
            visible: chip.dot
            anchors.verticalCenter: parent.verticalCenter
            width: 6
            height: 6
            radius: 3
            color: chip.look.caution
        }
        KIcon {
            visible: chip.iconName.length > 0
            anchors.verticalCenter: parent.verticalCenter
            width: KodosiTheme.scaled(10)
            height: KodosiTheme.scaled(10)
            name: chip.iconName
            color: chip.readyIcon ? chip.look.ready : chip.look.inkMuted
        }
        PlainLabel {
            anchors.verticalCenter: parent.verticalCenter
            text: chip.text
            color: chip.caution ? chip.look.caution : chip.active ? chip.look.ink : chip.look.inkMuted
            font.pixelSize: KodosiTheme.fontCaption
        }
        PlainLabel {
            visible: chip.added.length > 0
            anchors.verticalCenter: parent.verticalCenter
            text: chip.added
            color: chip.look.ready
            font.family: "monospace"
            font.pixelSize: KodosiTheme.fontCaption
        }
        PlainLabel {
            visible: chip.removed.length > 0
            anchors.verticalCenter: parent.verticalCenter
            text: chip.removed
            color: chip.look.danger
            font.family: "monospace"
            font.pixelSize: KodosiTheme.fontCaption
        }
    }
}
