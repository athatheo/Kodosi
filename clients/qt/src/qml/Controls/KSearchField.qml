import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic

SearchField {
    id: root

    implicitHeight: KodosiTheme.scaled(36)
    font.family: KodosiTheme.fontFamily
    font.pixelSize: KodosiTheme.fontBody
    selectTextByMouse: true
    palette.text: KodosiTheme.ink
    palette.placeholderText: KodosiTheme.inkFaint
    palette.highlight: KodosiTheme.accent
    palette.highlightedText: KodosiTheme.accentInk
    palette.button: "transparent"
    palette.dark: KodosiTheme.inkFaint
    Accessible.id: objectName
    Accessible.name: placeholderText
    onClearButtonPressed: contentItem.forceActiveFocus()

    background: Well {
        radius: height / 2
        border.width: root.activeFocus ? 1.5 : 1
        border.color: root.activeFocus ? KodosiTheme.alpha(KodosiTheme.accent, 0.75) : edge
    }
}
