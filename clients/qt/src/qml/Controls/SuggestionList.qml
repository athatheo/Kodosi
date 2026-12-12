import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic

ListView {
    required property int highlighted

    currentIndex: Math.min(highlighted, count - 1)
    highlightMoveDuration: 0
    keyNavigationEnabled: false
    clip: true
    boundsBehavior: Flickable.StopAtBounds
    interactive: contentHeight > height
    ScrollBar.vertical: KScrollBar {}

    // A resize or filtered model can move an unchanged selection outside the viewport.
    function revealSelection(): void {
        if (currentIndex >= 0 && interactive)
            positionViewAtIndex(currentIndex, ListView.Contain)
    }

    onHeightChanged: Qt.callLater(revealSelection)
    onModelChanged: Qt.callLater(revealSelection)
}
