import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

/// A thread that stays at its end while it grows, until someone reads further up.
ListView {
    id: list

    property Models.KeyedList thread: null
    /// Where someone reads: the row at the top, and how much of it is gone. Null at the end, which the list follows.
    property var reading: null
    readonly property bool following: reading === null
    /// The height in which the end was in sight, or 0 while it is not.
    property real endHeight: 0
    /// Nobody sees the thread, or a search says which row it shows.
    property bool paused: false
    /// All rows that the thread opens with are there. Later ones move in.
    property bool filled: count > 0
    property bool settled: false
    /// The row that a search found.
    property int foundRow: -1
    property bool resetting: false
    readonly property real lowest: Math.max(originY - topMargin, originY + contentHeight + bottomMargin - height)

    signal menuRequested(Item row, string words, string reportKind, real x, real y)

    /// Another conversation takes the place of this one. It opens where someone read it last.
    function open(where: var): void {
        latest.stop();
        reading = where?.id ? where : null;
        endHeight = 0;
        settled = false;
        Qt.callLater(settle);
    }
    function toEnd(): void {
        reading = null;
        // What comes in now moves the list by itself.
        if (atYEnd)
            return;
        latest.from = contentY;
        latest.to = lowest;
        latest.restart();
    }
    /// What someone opens in the thread stays under the pointer.
    function hold(): void {
        if (following)
            reading = place();
    }
    /// Someone moved the thread to where it is now.
    function note(): void {
        reading = atYEnd ? null : place();
    }
    /// The row at the top. Where the top is between two rows it is the lower one.
    function topRow(): int {
        const row = indexAt(1, contentY + 1);
        return row < 0 ? indexAt(1, contentY + spacing + 1) : row;
    }
    /// Where the thread stands. Without a row there, the place from before holds.
    function place(): var {
        const index = Math.max(0, topRow());
        const item = itemAtIndex(index);
        return item ? { id: thread.value(index).id, offset: contentY - item.y } : reading;
    }
    function settle(): void {
        if (paused || moving || bar.pressed || latest.running)
            return;
        if (count > 0) {
            forceLayout();
            // Who saw the end goes on to see it in a smaller thread, also after a step opened and held it.
            if (height < endHeight)
                reading = null;
            if (following)
                positionViewAtEnd();
            else
                showReading();
            endHeight = atYEnd ? height : 0;
        }
        settled = filled;
    }
    function showReading(): void {
        const top = topRow();
        const index = thread.value(top)?.id === reading.id ? top : thread.indexOfKey(reading.id);
        if (index < 0) {
            // The row is gone. A thread that opens without it shows its end.
            if (settled)
                reading = place();
            else if (filled)
                reading = null;
            return;
        }
        const shown = itemAtIndex(index);
        if (!shown || shown.y >= contentY + height || shown.y + shown.height <= contentY)
            positionViewAtIndex(index, ListView.Beginning);
        const item = itemAtIndex(index);
        if (item)
            contentY = Math.max(originY - topMargin, Math.min(item.y + Math.min(reading.offset, Math.max(0, item.height - 2)), lowest));
    }

    // Without reuseItems: Qt would keep rows of the conversation before and show their words in this one.
    model: resetting ? null : thread
    clip: true
    boundsBehavior: Flickable.StopAtBounds
    ScrollBar.vertical: KScrollBar {
        id: bar

        onPressedChanged: {
            if (pressed)
                return;
            list.note();
            Qt.callLater(list.settle);
        }
    }
    onContentYChanged: {
        if ((movingVertically || bar.pressed) && following !== atYEnd)
            note();
    }
    onMovementEnded: {
        note();
        Qt.callLater(settle);
    }
    onThreadChanged: {
        settled = false;
        Qt.callLater(settle);
    }
    onReadingChanged: Qt.callLater(settle)
    onPausedChanged: Qt.callLater(settle)
    onFilledChanged: Qt.callLater(settle)
    onCountChanged: Qt.callLater(settle)
    onWidthChanged: Qt.callLater(settle)
    onHeightChanged: Qt.callLater(settle)
    onContentHeightChanged: Qt.callLater(settle)

    // Qt can cancel a pending delegate after its old row index has become invalid.
    Connections {
        function onModelAboutToBeReset() {
            list.resetting = true;
        }
        function onModelReset() {
            list.resetting = false;
        }

        target: list.thread
    }
    NumberAnimation {
        id: latest

        target: list
        property: "contentY"
        duration: KodosiTheme.motionSoft
        easing.type: Easing.OutCubic
        onFinished: Qt.callLater(list.settle)
    }
}
