import QtQuick
import Kodosi.Models 1.0 as Models

ListView {
    id: list

    property Models.KeyedList thread: null
    property bool resetting: false
    model: resetting ? null : thread

    // Qt can cancel a pending delegate after its old row index has become invalid.
    Connections {
        target: list.thread
        function onModelAboutToBeReset() { list.resetting = true }
        function onModelReset() { list.resetting = false }
    }

    function rowAt(index: int): var {
        return thread ? thread.value(index) : model[index]
    }

    function readingPosition(): var {
        const index = Math.max(0, indexAt(1, contentY + spacing + 1))
        const item = itemAtIndex(index)
        const row = item ? rowAt(index) : null
        return row ? { id: row.id, offset: contentY - item.y } : null
    }

    function restorePosition(anchor: string, offset: real, current: var): bool {
        const first = indexAt(1, contentY + spacing + 1)
        const index = first >= 0 && rowAt(first)?.id === anchor ? first
                    : thread ? thread.indexOfKey(anchor) : model.findIndex(row => row.id === anchor)
        if (index < 0)
            return false
        // Resizing usually leaves the row on screen. Avoid moving to its
        // beginning for one frame before restoring the reader's offset.
        const visible = itemAtIndex(index)
        if (!visible || visible.y >= contentY + height || visible.y + visible.height <= contentY)
            positionViewAtIndex(index, ListView.Beginning)
        Qt.callLater(function() {
            if (!list || list.moving || !current(index))
                return
            const item = list.itemAtIndex(index)
            if (item) {
                const bottom = list.originY + list.contentHeight - list.height
                const within = Math.min(offset, Math.max(0, item.height - 2))
                list.contentY = Math.max(list.originY, Math.min(item.y + within, bottom))
            }
        })
        return true
    }
}
