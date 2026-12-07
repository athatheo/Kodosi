pragma ComponentBehavior: Bound
pragma Translator: "ChatThread"

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts

RowLayout {
    id: root

    required property Look look
    required property var rows
    property var hitsOf: null
    property int match: 0
    readonly property var matches: {
        const needle = field.text.trim().toLowerCase()
        if (!visible || !needle || !root.hitsOf)
            return []
        const result = []
        rows.forEach((row, index) => {
            const targets = root.hitsOf(row, needle) || []
            for (const target of targets)
                result.push({ row: index, target })
        })
        return result
    }
    readonly property var currentHit: matches.length ? matches[Math.min(match, matches.length - 1)] : null
    readonly property int matchRow: currentHit ? currentHit.row : -1
    readonly property string matchTarget: currentHit ? (currentHit.target || "") : ""

    signal closed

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
