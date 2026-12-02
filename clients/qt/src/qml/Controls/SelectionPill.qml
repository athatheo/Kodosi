import Kodosi 1.0
import QtQuick

Raised {
    radius: KodosiTheme.radiusSm
    fill: look.lifted

    Rectangle {
        x: -1.5
        anchors.verticalCenter: parent.verticalCenter
        width: 3
        height: 14
        radius: 1.5
        color: parent.look.accent
    }
}
