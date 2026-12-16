pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Shapes

Item {
    id: root

    required property rect targetRect
    property alias badge: label.data
    property color tint: KodosiTheme.accent
    property bool pointing: false
    property bool pressed: false
    property bool verified: false
    property bool reveal: false

    readonly property bool down: pressed || contact.running
    readonly property bool resting: framed && (pointing || (reveal && (!contact.running || KodosiTheme.reduceMotion)))
    readonly property real x0: Math.max(2, targetRect.x - 4)
    readonly property real y0: Math.max(2, targetRect.y - 4)
    readonly property real x1: Math.min(width - 2, targetRect.x + targetRect.width + 4)
    readonly property real y1: Math.min(height - 2, targetRect.y + targetRect.height + 4)
    readonly property bool framed: Math.min(targetRect.width, targetRect.height) > 4 && x1 > x0 && y1 > y0
    readonly property real contactX: targetRect.x + targetRect.width / 2
    readonly property real contactY: targetRect.y + targetRect.height / 2
    readonly property real tipX: !resting ? contactX : width - x1 >= 26 ? x1 : x0 >= 26 ? x0 : (x0 + x1) / 2
    readonly property real tipY: !resting ? contactY : height - y1 >= 30 ? y1 : y0 >= 30 ? y0 : (y0 + y1) / 2
    readonly property bool extendsLeft: (resting && tipX === x0) || tipX + 22 > width
    readonly property bool up: (resting && tipY === y0) || tipY + 24 > height
    readonly property bool inside: tipX >= 0 && tipY >= 0 && tipX < width && tipY < height

    anchors.fill: parent
    enabled: false
    Accessible.ignored: true

    function click(): void {
        contact.restart();
    }

    Timer { id: contact; interval: 100 }
    Shape {
        id: brackets

        readonly property string corners: {
            if (!root.framed)
                return "";
            const w = Math.min(12, width / 3);
            const h = Math.min(12, height / 3);
            const r = Math.min(KodosiTheme.radiusXs, w, h);
            let path = "";
            for (const dx of [-1, 1]) {
                for (const dy of [-1, 1]) {
                    const x = dx > 0 ? 0 : width;
                    const y = dy > 0 ? 0 : height;
                    path += `M ${x + w * dx} ${y} L ${x + r * dx} ${y} Q ${x} ${y} ${x} ${y + r * dy} L ${x} ${y + h * dy} `;
                }
            }
            return path;
        }

        visible: root.framed
        x: root.x0
        y: root.y0
        width: Math.max(0, root.x1 - root.x0)
        height: Math.max(0, root.y1 - root.y0)
        preferredRendererType: Shape.CurveRenderer
        ShapePath {
            strokeColor: KodosiTheme.darkLook.accentInk
            strokeWidth: 3.5
            capStyle: ShapePath.FlatCap
            fillColor: "transparent"
            PathSvg { path: brackets.corners }
        }
        ShapePath {
            strokeColor: root.verified && !contact.running ? KodosiTheme.ready : root.tint
            strokeWidth: 2
            capStyle: ShapePath.FlatCap
            fillColor: "transparent"
            PathSvg { path: brackets.corners }
        }
    }
    Rectangle {
        x: root.contactX - 13
        y: root.contactY - 13
        width: 26
        height: 26
        radius: 13
        color: "transparent"
        border.width: 2
        border.color: root.tint
        opacity: contact.running ? 1 : 0
        scale: KodosiTheme.reduceMotion ? 1 : 1.24 - 0.24 * opacity
        Behavior on opacity {
            enabled: !contact.running
            NumberAnimation { duration: KodosiTheme.motionFade; easing.type: Easing.BezierSpline; easing.bezierCurve: KodosiTheme.outCurve }
        }
    }
    Shape {
        visible: root.inside
        x: root.tipX
        y: root.tipY
        width: 16
        height: 21
        scale: root.down && !KodosiTheme.reduceMotion ? 0.95 : 1
        transformOrigin: Item.TopLeft
        preferredRendererType: Shape.CurveRenderer
        transform: Scale {
            xScale: root.extendsLeft ? -1 : 1
            yScale: root.up ? -1 : 1
        }
        Behavior on scale { NumberAnimation { duration: KodosiTheme.motionHover; easing.type: Easing.OutCubic } }
        Behavior on x { enabled: root.reveal && !contact.running; NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
        Behavior on y { enabled: root.reveal && !contact.running; NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
        ShapePath {
            fillColor: root.down ? KodosiTheme.accentStrong : root.tint
            strokeColor: KodosiTheme.darkLook.accentInk
            strokeWidth: 1.25
            joinStyle: ShapePath.RoundJoin
            PathSvg {
                path: "M 0 0 L 0.7 15.3 Q 0.8 17.6 2.6 16.1 L 5.7 13.5 L 8.6 19.7 Q 9.2 21.1 10.6 20.4 L 12.5 19.5 Q 13.9 18.9 13.2 17.5 L 10.3 11.6 L 14.8 11.4 Q 17.2 11.3 15.1 9.6 Z M 5.7 13.5 Q 7.6 11.7 10.3 11.6"
            }
        }
    }
    Item {
        id: label

        readonly property real after: Math.max(root.tipX + 19, root.framed ? root.x1 + 7 : 0)
        readonly property real before: Math.min(root.tipX - 19, root.framed ? root.x0 - 7 : root.width) - width
        readonly property bool leading: (root.extendsLeft && before >= 4) || after + width > root.width - 4
        readonly property bool stacked: leading && before < 4
        readonly property real below: Math.max(root.tipY + 24, root.framed ? root.y1 + 6 : 0)
        readonly property real above: Math.min(root.tipY - 24, root.framed ? root.y0 - 6 : root.height) - height

        visible: root.inside
        width: childrenRect.width
        height: childrenRect.height
        x: Math.max(4, Math.min(stacked ? root.tipX - width / 2 : leading ? before : after, root.width - width - 4))
        y: {
            const center = root.framed && width > 64 ? (root.y0 + root.y1) / 2 : root.tipY + (root.up ? -11 : 11);
            const top = stacked ? (below + height <= root.height - 4 ? below : above) : center - height / 2;
            return Math.max(4, Math.min(top, root.height - height - 4));
        }
    }
}
