pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick

ComposerInput {
    id: root

    required property bool command
    property Look look: KodosiTheme.terminalLook
    property string hint: ""
    property bool clearsOnEscape: true
    property bool holds: true
    property bool lit: true
    readonly property bool shouldBlink: activeFocus && visible && !KodosiTheme.reduceMotion && KodosiTheme.shown
    readonly property real cell: cellMetrics.advanceWidth
    readonly property real fitWidth: Math.ceil(leftPadding + hintMetrics.advanceWidth + rightPadding)

    function wake(): void {
        lit = true
        holds = true
        if (shouldBlink)
            blink.restart()
        else
            blink.stop()
    }

    color: root.look.ink
    selectionColor: KodosiTheme.alpha(root.look.accent, 0.35)
    selectedTextColor: root.look.ink
    font.family: "monospace"
    font.pixelSize: KodosiTheme.fontBody
    font.weight: Font.Medium
    multiline: !command
    wrapMode: command ? TextEdit.WrapAnywhere : TextEdit.Wrap
    selectByMouse: true
    cursorVisible: true
    topPadding: Math.max(0, (KodosiTheme.scaled(26) - lineMetrics.height) / 2)
    bottomPadding: topPadding
    leftPadding: 0
    rightPadding: cell + 9
    activeFocusOnTab: true
    Accessible.role: Accessible.EditableText
    Accessible.description: hint

    onTextChanged: {
        if (command && /[\r\n\t\u2028\u2029]/.test(text)) {
            const position = cursorPosition
            text = text.replace(/[\r\n\t\u2028\u2029]+/g, " ")
            cursorPosition = Math.min(position, length)
        }
        wake()
    }
    onCursorPositionChanged: wake()
    onActiveFocusChanged: wake()
    onShouldBlinkChanged: {
        if (shouldBlink) {
            wake()
        } else {
            blink.stop()
            lit = true
        }
    }

    Keys.onTabPressed: nextItemInFocusChain(true).forceActiveFocus(Qt.TabFocusReason)
    Keys.onBacktabPressed: nextItemInFocusChain(false).forceActiveFocus(Qt.BacktabFocusReason)
    Keys.onEscapePressed: event => {
        if (clearsOnEscape && length > 0)
            clear()
        else
            event.accepted = false
    }

    FontMetrics {
        id: lineMetrics
        font: root.font
    }
    TextMetrics {
        id: cellMetrics
        font: root.font
        text: "M"
    }
    TextMetrics {
        id: hintMetrics
        font: root.font
        text: root.hint
    }
    Timer {
        id: blink
        interval: root.holds ? 1100 : root.lit ? 560 : 440
        repeat: true
        running: root.shouldBlink
        onTriggered: {
            root.holds = false
            root.lit = !root.lit
        }
    }
    Text {
        x: root.leftPadding
        y: root.topPadding
        visible: root.length === 0
        text: root.hint
        textFormat: Text.PlainText
        color: root.look.inkFaint
        font: root.font
    }

    cursorDelegate: Item {
        width: root.cell
        height: root.cursorRectangle.height

        Rectangle {
            anchors.fill: parent
            anchors.topMargin: 1
            anchors.bottomMargin: 1
            radius: 1.5
            visible: !root.activeFocus || root.lit
            color: root.activeFocus ? root.look.accent : "transparent"
            border.width: root.activeFocus ? 0 : 1.5
            border.color: KodosiTheme.alpha(root.look.accent, 0.85)
        }
        Text {
            visible: root.activeFocus && root.lit
            text: root.cursorPosition < root.length ? root.getText(root.cursorPosition, root.cursorPosition + 1)
                : root.length === 0 ? root.hint.charAt(0) : ""
            textFormat: Text.PlainText
            color: root.look.terminal
            font: root.font
        }
    }
}
