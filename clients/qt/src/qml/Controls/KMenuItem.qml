pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

MenuItem {
    id: root

    property string iconName: ""
    property string image: ""
    property string agent: ""
    property string hint: ""
    property int badge: 0
    property bool destructive: false
    property bool current: false
    readonly property color tone: !enabled ? KodosiTheme.inkFaint : destructive ? KodosiTheme.danger : KodosiTheme.ink

    visible: !subMenu || (subMenu as KMenu)?.available !== false
    implicitHeight: visible ? 32 : 0
    leftPadding: 8
    rightPadding: 12

    indicator: Item {}
    arrow: Item {}
    contentItem: RowLayout {
        spacing: 9

        Item {
            visible: root.iconName.length > 0 || root.image.length > 0 || root.agent.length > 0 || mark.active
            Layout.preferredWidth: 18
            Layout.preferredHeight: 18

            Image {
                anchors.centerIn: parent
                width: 16
                height: 16
                visible: root.image.length > 0
                source: root.image
                sourceSize: Qt.size(32, 32)
                smooth: true
            }
            KIcon {
                anchors.centerIn: parent
                width: KodosiTheme.scaled(14)
                height: KodosiTheme.scaled(14)
                visible: root.agent.length === 0 && root.image.length === 0
                name: root.iconName
                color: !root.enabled ? KodosiTheme.inkFaint : root.destructive ? KodosiTheme.danger : root.highlighted ? KodosiTheme.ink : KodosiTheme.inkMuted
            }
            Loader {
                anchors.fill: parent
                active: root.agent.length > 0
                sourceComponent: AgentMark {
                    program: root.agent
                    size: 18
                }
            }
            Loader {
                id: mark

                anchors.centerIn: parent
                active: !!root.subMenu && !!(root.subMenu as KMenu)?.mark
                sourceComponent: active ? (root.subMenu as KMenu).mark : null
            }
        }
        PlainLabel {
            Layout.fillWidth: true
            text: root.text
            color: root.tone
            verticalAlignment: Text.AlignVCenter
            elide: Text.ElideRight
        }
        PlainLabel {
            readonly property string shown: root.hint.length > 0 ? root.hint : (root.subMenu as KMenu)?.hint ?? ""

            visible: shown.length > 0
            Layout.maximumWidth: 120
            text: shown
            color: KodosiTheme.inkFaint
            font.pixelSize: KodosiTheme.fontCaption
            elide: Text.ElideRight
        }
        CountBadge {
            count: root.badge
        }
        KIcon {
            visible: root.current || (root.checkable && root.checked)
            Layout.preferredWidth: KodosiTheme.scaled(12)
            Layout.preferredHeight: KodosiTheme.scaled(12)
            name: "check"
            color: KodosiTheme.accentStrong
        }
        KIcon {
            visible: !!root.subMenu
            Layout.preferredWidth: KodosiTheme.scaled(11)
            Layout.preferredHeight: KodosiTheme.scaled(11)
            name: "chevron-right"
            color: root.highlighted ? KodosiTheme.inkMuted : KodosiTheme.inkFaint
        }
    }
    background: Bezel {
        visible: root.highlighted && root.enabled
        radius: KodosiTheme.radiusSm
        quiet: true
        fill: KodosiTheme.look.buttonFace(true)
    }
}
