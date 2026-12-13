pragma ComponentBehavior: Bound
pragma Translator: "ChatThread"

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

RowLayout {
    id: root

    required property Look look
    required property Models.KeyedList thread
    required property var hitsOf
    readonly property string needle: visible ? field.text.trim().toLowerCase() : ""
    property var results: ({ hits: [], index: 0 })
    readonly property var matches: results.hits
    readonly property int match: results.index
    readonly property var currentHit: results.hits[results.index] ?? null
    readonly property int matchRow: currentHit ? currentHit.row : -1
    readonly property string matchTarget: currentHit ? (currentHit.target || "") : ""

    signal closed

    function scan(first: int, last: int, all: bool): void {
        const hits = []
        for (let row = first; row <= last; ++row) {
            const line = thread.value(row)
            for (const target of hitsOf(line, needle))
                hits.push({ row, target, id: line.id })
        }
        let end = matches.length
        while (!all && end > 0 && matches[end - 1].row > last)
            --end
        let start = end
        while (start > 0 && matches[start - 1].row >= first)
            --start
        if (end - start === hits.length && hits.every((hit, i) =>
            hit.row === matches[start + i].row && hit.target === matches[start + i].target && hit.id === matches[start + i].id))
            return
        const next = matches.slice(0, start).concat(hits, matches.slice(end))
        // Publish rows and position together so inserting history never opens a different tool.
        const previous = currentHit
        let kept = -1
        if (previous) {
            kept = next.findIndex(hit => hit.id === previous.id && hit.target === previous.target)
            if (kept >= 0 && next[kept].row === previous.row)
                next[kept] = previous
            // A command can move to a different group as its history arrives.
            if (kept < 0)
                kept = next.findIndex(hit => hit.target === previous.target)
        }
        const index = kept >= 0 ? kept : Math.max(0, Math.min(match, next.length - 1))
        results = { hits: next, index }
    }
    property bool pendingRebuild: false
    function scheduleRebuild(): void {
        pendingRebuild = true
        Qt.callLater(root.rebuild)
    }
    function rebuild(): void {
        pendingRebuild = false
        if (needle && thread)
            scan(0, thread.count - 1, true)
    }
    function restart(): void {
        if (matches.length)
            results = { hits: [], index: 0 }
        rebuild()
    }
    onNeedleChanged: restart()
    onThreadChanged: restart()
    Connections {
        target: root.needle ? root.thread : null
        function onDataChanged(first, last) {
            if (!root.pendingRebuild)
                root.scan(first.row, last.row, false)
        }
        function onRowsInserted() { root.scheduleRebuild() }
        function onRowsRemoved() { root.scheduleRebuild() }
        function onRowsMoved() { root.scheduleRebuild() }
        function onModelReset() { root.scheduleRebuild() }
    }

    function find(): void {
        visible = true
        field.forceActiveFocus()
        field.selectAll()
    }
    function close(): void {
        visible = false
        field.clear()
        closed()
    }
    function move(step: int): void {
        if (matches.length)
            results = { hits: matches, index: (match + step + matches.length) % matches.length }
    }
    visible: false
    spacing: 4
    KTextField {
        id: field
        Layout.fillWidth: true
        compact: true
        placeholderText: qsTr("Find in chat")
        Accessible.name: placeholderText
        onAccepted: root.move(1)
        Keys.onEscapePressed: root.close()
    }
    PlainLabel {
        visible: field.text.trim().length > 0
        text: (root.matches.length ? root.match + 1 : 0) + "/" + root.matches.length
        color: root.look.inkMuted
        font.pixelSize: KodosiTheme.fontCaption
    }
    KIconButton {
        glyph: "arrow-up"
        terminalLook: root.look
        Accessible.name: qsTr("Previous match")
        enabled: root.matches.length > 1
        onClicked: root.move(-1)
    }
    KIconButton {
        glyph: "arrow-down"
        terminalLook: root.look
        Accessible.name: qsTr("Next match")
        enabled: root.matches.length > 1
        onClicked: root.move(1)
    }
    KIconButton {
        glyph: "close"
        terminalLook: root.look
        Accessible.name: qsTr("Close")
        onClicked: root.close()
    }
}
