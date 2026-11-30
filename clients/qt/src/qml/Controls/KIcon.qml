import Kodosi 1.0
import QtQuick
import QtQuick.Shapes

Item {
    id: root

    property string name: ""
    property color color: KodosiTheme.inkMuted
    property real strokeWidth: 1.8
    property bool filled: false

    readonly property string path1: {
        switch (name) {
        case "plus": return "M12 5 V19 M5 12 H19"
        case "keyboard": return "M4 6 H20 Q22 6 22 8 V16 Q22 18 20 18 H4 Q2 18 2 16 V8 Q2 6 4 6 Z M6 10 H6.1 M10 10 H10.1 M14 10 H14.1 M18 10 H18.1 M8 14 H16"
        case "line-height": return "M11 6 H21 M11 12 H21 M11 18 H21 M5 5 V19 M3 7 L5 5 L7 7 M3 17 L5 19 L7 17"
        case "text": return "M3 5 H21 M3 10 H17 M3 15 H21 M3 20 H13"
        case "text-size": return "M3 10 H9 M6 10 V20 M10 4 H21 M15.5 4 V20"
        case "chat": return "M4 4 H20 V16 H10 L5 20 V16 H4 Z M8 8 H16 M8 12 H13"
        case "tasks": return "M3 6 L5 8 L8 4 M11 6 H21 M3 13 L5 15 L8 11 M11 13 H21 M4 20 H7 M11 20 H21"
        case "repository": return "M12 3 L20 7.5 V16.5 L12 21 L4 16.5 V7.5 Z M4 7.5 L12 12 L20 7.5 M12 12 V21 M8 5.25 L16 9.75"
        case "send": return "M12 20 V4 M5 11 L12 4 L19 11"
        case "agent": return "M12 3 L14.5 9.5 L21 12 L14.5 14.5 L12 21 L9.5 14.5 L3 12 L9.5 9.5 Z"
        case "person": return "M12 11.5 A3.5 3.5 0 1 0 12 4.5 A3.5 3.5 0 1 0 12 11.5 M5.5 19.5 Q5.5 14 12 14 Q18.5 14 18.5 19.5"
        case "wind": return "M3 9 H13 A3 3 0 1 0 10 6 M3 13 H18 A3 3 0 1 1 15 16 M3 17 H9"
        case "sparkle": return "M12 3 Q13 11 21 12 Q13 13 12 21 Q11 13 3 12 Q11 11 12 3 Z"
        case "bolt": return "M13 2 L3 14 H12 L11 22 L21 10 H12 Z"
        case "more": return "M5 12 H5.1 M12 12 H12.1 M19 12 H19.1"
        case "minus": return "M5 12 H19"
        case "window-minimize": return "M4.5 12 H19.5"
        case "window-maximize": return "M5 5 H19 V19 H5 Z"
        case "window-restore": return "M5 9 H15 V19 H5 Z M9 5 H19 V15"
        case "window-close": return "M5.5 5.5 L18.5 18.5 M18.5 5.5 L5.5 18.5"
        case "branch": return "M6 3 V15 M18 3 A3 3 0 1 0 18 9 A3 3 0 1 0 18 3 M6 15 A3 3 0 1 0 6 21 A3 3 0 1 0 6 15 M18 9 A9 9 0 0 1 9 18"
        case "issue": return "M12 4 A8 8 0 1 0 12 20 A8 8 0 1 0 12 4 M12 10.5 A1.5 1.5 0 1 0 12 13.5 A1.5 1.5 0 1 0 12 10.5"
        case "pin": return "M9 3 H15 M10 3 V9 L7 13 H17 L14 9 V3 M12 13 V21"
        case "folder": return "M3 7.5 Q3 6 4.5 6 H9 L11 8 H19.5 Q21 8 21 9.5 V18 Q21 20 19 20 H5 Q3 20 3 18 Z"
        case "command": return "M9 7 A3 3 0 1 0 6 10 H18 A3 3 0 1 0 15 7 V17 A3 3 0 1 0 18 14 H6 A3 3 0 1 0 9 17 Z"
        case "people": return "M8.5 11 A3 3 0 1 0 8.5 5 A3 3 0 1 0 8.5 11 M15.5 10 A2.5 2.5 0 1 0 15.5 5 A2.5 2.5 0 1 0 15.5 10 M3.5 19 Q3.5 13.5 8.5 13.5 Q13.5 13.5 13.5 19 M13 13 Q20.5 12.5 20.5 18"
        case "sliders": return "M4 7 H10 M14 7 H20 M12 5 A2 2 0 1 0 12 9 A2 2 0 1 0 12 5 M4 17 H7 M11 17 H20 M9 15 A2 2 0 1 0 9 19 A2 2 0 1 0 9 15"
        case "gear": return "M10.35 5.4 L10.62 3.31 A8.8 8.8 0 0 1 13.38 3.31 L13.65 5.4 A6.8 6.8 0 0 1 15.5 6.17 L17.17 4.88 A8.8 8.8 0 0 1 19.12 6.83 L17.83 8.5 A6.8 6.8 0 0 1 18.6 10.35 L20.69 10.62 A8.8 8.8 0 0 1 20.69 13.38 L18.6 13.65 A6.8 6.8 0 0 1 17.83 15.5 L19.12 17.17 A8.8 8.8 0 0 1 17.17 19.12 L15.5 17.83 A6.8 6.8 0 0 1 13.65 18.6 L13.38 20.69 A8.8 8.8 0 0 1 10.62 20.69 L10.35 18.6 A6.8 6.8 0 0 1 8.5 17.83 L6.83 19.12 A8.8 8.8 0 0 1 4.88 17.17 L6.17 15.5 A6.8 6.8 0 0 1 5.4 13.65 L3.31 13.38 A8.8 8.8 0 0 1 3.31 10.62 L5.4 10.35 A6.8 6.8 0 0 1 6.17 8.5 L4.88 6.83 A8.8 8.8 0 0 1 6.83 4.88 L8.5 6.17 A6.8 6.8 0 0 1 10.35 5.4 Z M14.7 12 A2.7 2.7 0 1 0 9.3 12 A2.7 2.7 0 1 0 14.7 12"
        case "chevron-down": return "M5 9 L12 16 L19 9"
        case "chevron-up": return "M5 15 L12 8 L19 15"
        case "chevrons": return "M7 9.5 L12 4.5 L17 9.5 M7 14.5 L12 19.5 L17 14.5"
        case "close": return "M6 6 L18 18 M18 6 L6 18"
        case "eye": return "M2.5 12 Q12 3.5 21.5 12 Q12 20.5 2.5 12 Z M12 9.2 A2.8 2.8 0 1 0 12 14.8 A2.8 2.8 0 1 0 12 9.2"
        case "eye-off": return "M2.5 12 Q12 3.5 21.5 12 Q12 20.5 2.5 12 Z M12 9.2 A2.8 2.8 0 1 0 12 14.8 A2.8 2.8 0 1 0 12 9.2 M4 4 L20 20"
        case "record": return "M12 3.5 A8.5 8.5 0 1 0 12 20.5 A8.5 8.5 0 1 0 12 3.5 M12 8.5 A3.5 3.5 0 1 0 12 15.5 A3.5 3.5 0 1 0 12 8.5"
        case "stop": return "M7 7 H17 V17 H7 Z"
        case "chevron-left": return "M15 5 L8 12 L15 19"
        case "chevron-right": return "M9 5 L16 12 L9 19"
        case "chevron-compact-right": return "M9.5 4 L14.5 12 L9.5 20"
        case "terminal": return "M4 5 H20 V19 H4 Z M7 9 L10 12 L7 15 M12 15 H17"
        case "refresh": return "M19 8 A8 8 0 1 0 20 14 M19 4 V8 H15"
        case "focus": return "M4 9 V4 H9 M15 4 H20 V9 M20 15 V20 H15 M9 20 H4 V15"
        case "grid": return "M4 4 H10 V10 H4 Z M14 4 H20 V10 H14 Z M4 14 H10 V20 H4 Z M14 14 H20 V20 H14 Z"
        case "single": return "M4 4 H20 V20 H4 Z"
        case "disclosure": return "M8.5 5.5 L17 12 L8.5 18.5 Z"
        case "check": return "M5 12.5 L10 17 L19 7"
        case "box": return "M7 4 H17 Q20 4 20 7 V17 Q20 20 17 20 H7 Q4 20 4 17 V7 Q4 4 7 4 Z"
        case "box-check": return "M7 4 H17 Q20 4 20 7 V17 Q20 20 17 20 H7 Q4 20 4 17 V7 Q4 4 7 4 Z M8 12.5 L11 15.5 L16.5 9"
        case "hand": return "M8 13 V6.5 M11 12 V4.5 M14 12 V5 M17 13 V7.5 M8 13 V15 Q8 20 12.5 20 Q17 20 17 15 V13 M8 15.5 L5 12.5"
        case "wave": return "M8.35 11.79 L10.36 5.61 M11.51 11.76 L13.83 4.63 M14.37 12.69 L16.53 6.03 M16.91 14.57 L18.61 9.34 M8.35 11.79 L7.73 13.69 Q6.19 18.45 10.47 19.84 Q14.75 21.23 16.29 16.47 L16.91 14.57 M7.58 14.17 L5.65 10.39 M18.4 3.2 Q20.6 4.1 21.3 6.5 M4.3 15.6 Q3.3 17.7 4.3 19.9"
        case "question": return "M8.5 9 Q8.5 5 12 5 Q15.5 5 15.5 8.5 Q15.5 11 12 12.5 V14.5 M12 18.5 V18.6"
        case "key": return "M12 4 A3.5 3.5 0 1 0 12 11 A3.5 3.5 0 1 0 12 4 M12 11 V20 M12 16 H15 M12 19.5 H14.5"
        case "warning": return "M12 3 L22 20 H2 Z M12 9 V14 M12 17 V17.1"
        case "project": return "M12 3 L20 7 V17 L12 21 L4 17 V7 Z M8 9 L12 7 L16 9 V15 L12 17 L8 15 Z"
        case "sidebar": return "M4 5 H20 V19 H4 Z M9 5 V19"
        case "document": return "M6 3 H14 L19 8 V21 H6 Z M14 3 V8 H19 M9 12 H16 M9 16 H16"
        case "search": return "M10.5 4 A6.5 6.5 0 1 0 10.5 17 A6.5 6.5 0 1 0 10.5 4 M15.5 15.5 L20 20"
        case "at": return "M16 12 A4 4 0 1 0 8 12 A4 4 0 1 0 16 12 M16 8 V13.5 A2.5 2.5 0 0 0 21 13.5 V12 A9 9 0 1 0 17.5 19.2"
        case "lock": return "M6 11 H18 V20 H6 Z M8.5 11 V8 A3.5 3.5 0 0 1 15.5 8 V11"
        case "history": return "M4 12 A8 8 0 1 0 6.5 6.2 M4 4 V8 H8 M12 8 V12 L15 14"
        case "copy": return "M9 9 H19 V20 H9 Z M5 15 V4 H15"
        case "share": return "M10 11 A3.5 3.5 0 1 0 10 4 A3.5 3.5 0 1 0 10 11 M3.5 20 Q3.5 14 10 14 Q13 14 14.6 15.4 M18 14 V20 M15 17 H21"
        case "return": return "M19 6 V11 Q19 14 16 14 H5.5 M9.5 10 L5.5 14 L9.5 18"
        case "arrow-right": return "M5 12 H19 M13 6 L19 12 L13 18"
        case "turn-down-right": return "M6 4 V10 Q6 15 11 15 H19 M15 11 L19 15 L15 19"
        case "notes": return "M5 3.5 H16.5 V20.5 H5 Z M16.5 7 H20 V11 H16.5 M16.5 13.5 H20 V17.5 H16.5 M8.5 8.5 H13 M8.5 12 H13"
        case "pencil": return "M4 20 L5 15.5 L16 4.5 L19.5 8 L8.5 19 Z M14 6.5 L17.5 10"
        case "play": return "M8 5 L19 12 L8 19 Z"
        case "link": return "M10 14 A4 4 0 0 0 15.7 14.3 L19 11 A4 4 0 0 0 13.3 5.3 L12 6.6 M14 10 A4 4 0 0 0 8.3 9.7 L5 13 A4 4 0 0 0 10.7 18.7 L12 17.4"
        case "laptop": return "M5 6 H19 V16 H5 Z M2.5 19 H21.5"
        case "phone": return "M8.5 3 H15.5 Q17.5 3 17.5 5 V19 Q17.5 21 15.5 21 H8.5 Q6.5 21 6.5 19 V5 Q6.5 3 8.5 3 Z M10.5 18 H13.5"
        case "offline": return "M2.5 9 Q12 1.5 21.5 9 M6 12.5 Q12 8 18 12.5 M9.5 16 Q12 14 14.5 16 M12 19.5 H12.1 M4 4 L20 20"
        case "server": return "M4 4.5 H20 V10.5 H4 Z M4 13.5 H20 V19.5 H4 Z M7.5 7.5 H7.6 M7.5 16.5 H7.6"
        case "container": return "M12 3.5 L20 7.5 V16.5 L12 20.5 L4 16.5 V7.5 Z M4 7.5 L12 11.5 L20 7.5 M12 11.5 V20.5 M8 5.5 L16 9.5"
        case "hash": return "M10 4 L8 20 M16 4 L14 20 M5 9 H19.5 M4.5 15 H19"
        case "cube": return "M12 3.5 L20 7.5 V16.5 L12 20.5 L4 16.5 V7.5 Z M4 7.5 L12 11.5 L20 7.5 M12 11.5 V20.5"
        case "info": return "M12 4 A8 8 0 1 0 12 20 A8 8 0 1 0 12 4 M12 11 V16 M12 8 V8.1"
        case "prompt": return "M8 6 L14 12 L8 18"
        case "power": return "M12 3 V11 M7.1 6.3 A7.5 7.5 0 1 0 16.9 6.3"
        case "alarm": return "M12 6.5 A7 7 0 1 0 12 20.5 A7 7 0 1 0 12 6.5 M12 10 V13.5 L14.5 15 M4 6.5 L7 4 M20 6.5 L17 4"
        case "moon": return "M20 14.5 A8 8 0 1 1 9.5 4 A6.5 6.5 0 0 0 20 14.5 Z"
        case "sun": return "M12 8 A4 4 0 1 0 12 16 A4 4 0 1 0 12 8 M12 2.5 V5 M12 19 V21.5 M2.5 12 H5 M19 12 H21.5 M5.3 5.3 L7 7 M17 17 L18.7 18.7 M18.7 5.3 L17 7 M7 17 L5.3 18.7"
        case "leave": return "M14 4 H7 Q5 4 5 6 V18 Q5 20 7 20 H14 M10 12 H20 M16.5 8.5 L20 12 L16.5 15.5"
        case "trash": return "M4 7 H20 M9.5 7 V4.5 H14.5 V7 M6.5 7 L7.5 20 H16.5 L17.5 7 M10 11 V16 M14 11 V16"
        case "canvas": return "M3 4 H21 V20 H3 Z M6.5 7.5 H17.5 V16.5 H6.5 Z M6.5 14.5 L10 11 L12.5 13.5 L14.5 11.5 L17.5 14.5"
        case "files": return "M9 7 H15 L19 11 V21 H9 Z M15 7 V11 H19 M5 17 V3 H12"
        case "page": return "M6 3 H14 L19 8 V21 H6 Z M14 3 V8 H19 M9 12 H16 M9 15 H16 M9 18 H13"
        case "picture": return "M4 5 H20 V19 H4 Z M4 16 L9 11 L13 15 L16 12 L20 16 M15.5 7.5 A1.5 1.5 0 1 0 15.5 10.5 A1.5 1.5 0 1 0 15.5 7.5"
        case "document": return "M6 3 H14 L19 8 V21 H6 Z M14 3 V8 H19 M9 11.5 H13 M9 15 H16 M9 18 H16"
        case "sheet": return "M4 5 H20 V19 H4 Z M4 9.5 H20 M4 14 H20 M9.5 5 V19"
        case "presentation": return "M3 4.5 H21 M4.5 4.5 V15.5 H19.5 V4.5 M12 15.5 V20 M8.5 20 H15.5"
        case "bell": return "M12 3 V5 M6 16.5 V11 A6 6 0 0 1 18 11 V16.5 L19.5 18 H4.5 Z M10 20.5 A2 2 0 0 0 14 20.5"
        case "display": return "M3 4 H21 V16 H3 Z M8 20 H16 M12 16 V20"
        case "window": return "M3 5 H21 V19 H3 Z M3 9 H21"
        case "shrink": return "M4 14 H10 V20 M20 10 H14 V4 M14 10 L21 3 M3 21 L10 14"
        case "globe": return "M12 3.5 A8.5 8.5 0 1 0 12 20.5 A8.5 8.5 0 1 0 12 3.5 M3.5 12 H20.5 M12 3.5 Q7 12 12 20.5 M12 3.5 Q17 12 12 20.5"
        case "save": return "M12 4 V15 M7.5 10.5 L12 15 L16.5 10.5 M5 14 V19 H19 V14"
        case "open": return "M14 4 H20 V10 M20 4 L11 13 M18 14 V19 H5 V6 H10"
        default: return ""
        }
    }

    implicitWidth: 18
    implicitHeight: 18

    Shape {
        width: 24
        height: 24
        anchors.centerIn: parent
        scale: Math.min(root.width, root.height) / 24
        preferredRendererType: Shape.CurveRenderer

        ShapePath {
            strokeColor: root.color
            strokeWidth: root.strokeWidth
            fillColor: root.filled ? root.color : "transparent"
            capStyle: ShapePath.RoundCap
            joinStyle: ShapePath.RoundJoin
            PathSvg { path: root.path1 }
        }
    }
}
