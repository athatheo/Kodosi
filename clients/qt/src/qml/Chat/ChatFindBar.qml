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
    property int match: 0
    property var matches: []
    readonly property var currentHit: matches.length ? matches[Math.min(match, matches.length - 1)] : null
    readonly property int matchRow: currentHit ? currentHit.row : -1
    readonly property string matchTarget: currentHit ? (currentHit.target || "") : ""

    signal closed

    function scan(first: int, last: int, all: bool): void {
        const rows = thread.values
        const hits = []
        for (let row = first; row <= last; ++row) {
            for (const target of hitsOf(rows[row], needle))
                hits.push({ row, target })
        }
        let end = matches.length
        while (!all && end > 0 && matches[end - 1].row > last)
            --end
        let start = end
        while (start > 0 && matches[start - 1].row >= first)
            --start
        if (end - start === hits.length && hits.every((hit, i) =>
            hit.row === matches[start + i].row && hit.target === matches[start + i].target))
            return
        matches = matches.slice(0, start).concat(hits, matches.slice(end))
    }
    function rebuild(): void {
        if (needle && thread)
            scan(0, thread.count - 1, true)
        else
            matches = []
    }
    onNeedleChanged: rebuild()
    onThreadChanged: rebuild()
    Connections {
        target: root.needle ? root.thread : null
        function onDataChanged(first, last) { root.scan(first.row, last.row, false) }
        function onRowsInserted() { Qt.callLater(root.rebuild) }
        function onRowsRemoved() { Qt.callLater(root.rebuild) }
        function onRowsMoved() { Qt.callLater(root.rebuild) }
        function onModelReset() { Qt.callLater(root.rebuild) }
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
            match = (Math.min(match, matches.length - 1) + step + matches.length) % matches.length
    }
    visible: false
    spacing: 4
    KTextField {
        id: field
        Layout.fillWidth: true
        compact: true
        placeholderText: qsTr("Find in chat")
        Accessible.name: placeholderText
        onTextChanged: root.match = 0
        onAccepted: root.move(1)
        Keys.onEscapePressed: root.close()
    }
    PlainLabel {
        visible: field.text.trim().length > 0
        text: (root.matches.length ? Math.min(root.match + 1, root.matches.length) : 0) + "/" + root.matches.length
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
