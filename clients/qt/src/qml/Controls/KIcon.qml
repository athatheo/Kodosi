import Kodosi 1.0
import QtQuick
import QtQuick.Shapes

Item {
    id: root

    property string name: ""
    property color color: KodosiTheme.inkMuted
    property bool solid: false

    implicitWidth: 18
    implicitHeight: 18

    Shape {
        width: 24
        height: 24
        anchors.centerIn: parent
        scale: Math.min(root.width, root.height) / 24
        preferredRendererType: Shape.CurveRenderer

        ShapePath {
            strokeColor: "transparent"
            fillColor: root.color
            fillRule: ShapePath.WindingFill
            PathSvg { path: (root.solid ? KIconPaths.solid[root.name] : undefined) ?? KIconPaths.line[root.name] ?? "" }
        }
    }
}
