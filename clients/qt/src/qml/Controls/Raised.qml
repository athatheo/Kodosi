pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick

Item {
    id: root

    property Look look: KodosiTheme.look
    property real radius: KodosiTheme.radiusLg
    property color fill: look.raised
    property int elevation: 1
    property bool rim: true
    property bool solid: false

    readonly property int layers: elevation === 1 ? 3 : elevation === 2 ? 5 : 7
    readonly property real step: elevation === 1 ? 0.75 : elevation === 2 ? 1.4 : 2.1
    readonly property real drop: elevation === 1 ? 2 : elevation === 2 ? 5 : 9

    Repeater {
        model: root.layers

        Rectangle {
            required property int index
            readonly property real grow: (index + 1) * root.step

            x: -grow + (root.drop + index * root.step) * 0.4
            y: -grow + root.drop + index * root.step * 0.9
            width: root.width + grow * 2
            height: root.height + grow * 2
            radius: Math.min(root.radius + grow, height / 2)
            color: root.look.shadow
            opacity: (root.elevation === 1 ? 0.1 : 0.085) * root.look.shadowStrength
        }
    }
    Rectangle {
        anchors.fill: parent
        radius: root.radius
        visible: root.rim
        gradient: Gradient {
            GradientStop {
                position: 0
                color: Qt.tint(Qt.tint(root.fill, root.look.highlight), KodosiTheme.alpha(root.look.hairline, 0.35))
            }
            GradientStop {
                position: 1
                color: Qt.tint(Qt.tint(root.fill, root.look.lowlight), KodosiTheme.alpha(root.look.hairline, 0.45))
            }
        }
    }
    Rectangle {
        id: face

        anchors.fill: parent
        anchors.margins: root.rim ? 1 : 0
        radius: Math.max(0, root.radius - (root.rim ? 1 : 0))
        color: root.fill

        Behavior on color { ColorAnimation { duration: KodosiTheme.motionHover } }

        Rectangle {
            readonly property real inset: Math.ceil(face.radius * 0.3) + 1

            x: inset
            y: inset
            width: face.width - 2 * inset
            height: face.height - 2 * inset
            visible: root.solid && face.color.a === 1 && width > 0 && height > 0
            color: face.color
        }
    }
}
