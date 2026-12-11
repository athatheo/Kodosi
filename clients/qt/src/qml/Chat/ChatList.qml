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

    function readingPosition(rows: var): var {
        const index = Math.max(0, indexAt(1, contentY + spacing + 1))
        const item = itemAtIndex(index)
        if (!item || !rows[index])
            return null
        return { id: rows[index].id, offset: contentY - item.y }
    }

    function restorePosition(rows: var, anchor: string, offset: real, current: var): bool {
        const index = rows.findIndex(row => row.id === anchor)
        if (index < 0)
            return false
        positionViewAtIndex(index, ListView.Beginning)
        Qt.callLater(function() {
            if (!list || list.moving || !current(index))
                return
            const item = list.itemAtIndex(index)
            if (item) {
                const bottom = list.originY + list.contentHeight - list.height
                list.contentY = Math.max(list.originY, Math.min(item.y + offset, bottom))
            }
        })
        return true
    }
}
