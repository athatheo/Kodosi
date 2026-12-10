pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

ColumnLayout {
    id: root

    readonly property bool changed: family.text !== Models.DesktopSettings.fontFamily || size.value !== Models.DesktopSettings.fontSize
        || cursorStyle !== Models.DesktopSettings.cursorStyle || scrollback.value !== Models.DesktopSettings.scrollbackLines
        || blink.checked !== Models.DesktopSettings.cursorBlink || lineHeight.value !== storedLineHeight
    readonly property int storedLineHeight: Math.round(Models.DesktopSettings.lineHeight * 100)
    property int cursorStyle: Models.DesktopSettings.cursorStyle

    function revert(): void {
        family.text = Models.DesktopSettings.fontFamily;
        size.value = Models.DesktopSettings.fontSize;
        lineHeight.value = storedLineHeight;
        cursorStyle = Models.DesktopSettings.cursorStyle;
        scrollback.value = Models.DesktopSettings.scrollbackLines;
        blink.checked = Models.DesktopSettings.cursorBlink;
    }

    spacing: 18

    Connections {
        function onSettingsChanged() {
            root.revert();
        }

        target: Models.DesktopSettings
    }
    Item {
        Layout.fillWidth: true
        implicitHeight: 104

        Raised { anchors.fill: parent; radius: KodosiTheme.radiusTile; look: KodosiTheme.terminalLook; fill: KodosiTheme.terminalLook.terminal; rim: false; elevation: 2 }
        Column {
            x: 16
            y: 14
            spacing: 2 + Math.max(0, Math.round((lineHeight.value / 100 - 1) * size.value))

            Row {
                spacing: size.value * 0.6
                Text { text: "~/kodosi ❯"; color: KodosiTheme.terminalLook.inkFaint; font.family: family.text; font.pixelSize: size.value }
                Text { text: "claude"; color: KodosiTheme.terminalLook.ink; font.family: family.text; font.pixelSize: size.value }
            }
            Text { text: "✻ " + qsTr("Welcome back. What are we building?"); color: KodosiTheme.terminalLook.accent; font.family: family.text; font.pixelSize: size.value }
            Row {
                spacing: size.value * 0.6
                Text { text: "~/kodosi ❯"; color: KodosiTheme.terminalLook.inkFaint; font.family: family.text; font.pixelSize: size.value }
                CursorBlock {
                    anchors.bottom: parent.bottom
                    width: root.cursorStyle === 1 ? 2 : size.value * 0.6
                    height: root.cursorStyle === 2 ? 2 : size.value * 1.15
                    blinks: blink.checked
                    color: KodosiTheme.terminalLook.accent
                }
            }
        }
    }
    ListGroup {
        Layout.fillWidth: true

        ListRow {
            iconName: "appearance"
            tint: KodosiTheme.tileGraphite
            title: qsTr("Appearance")

            SegmentedPill {
                compact: true
                identifier: "settings.appearance"
                options: [
                    { value: Models.Appearance.System, label: qsTr("Auto") },
                    { value: Models.Appearance.Light, label: qsTr("Light"), icon: "sun" },
                    { value: Models.Appearance.Dark, label: qsTr("Dark"), icon: "moon" }
                ]
                currentValue: Models.Appearance.preference
                onActivated: value => Models.Appearance.setPreference(value)
            }
        }
        ListRow {
            iconName: "text-size"
            tint: KodosiTheme.tileGraphite
            title: qsTr("Text size")

            SegmentedPill {
                compact: true
                identifier: "settings.textSize"
                options: [
                    { value: Models.Appearance.Small, label: qsTr("Small") },
                    { value: Models.Appearance.Normal, label: qsTr("Normal") },
                    { value: Models.Appearance.Large, label: qsTr("Large") },
                    { value: Models.Appearance.Larger, label: qsTr("Larger") }
                ]
                currentValue: Models.Appearance.textSize
                onActivated: value => Models.Appearance.setTextSize(value)
            }
        }
        ListRow {
            iconName: "text-format"
            tint: KodosiTheme.tileGraphite
            title: qsTr("App font")

            SegmentedPill {
                compact: true
                identifier: "settings.appFont"
                options: [
                    { value: Models.Appearance.SystemFont, label: qsTr("System") },
                    { value: Models.Appearance.KodosiFont, label: "Kodosi" }
                ]
                currentValue: Models.Appearance.appFont
                onActivated: value => Models.Appearance.setAppFont(value)
            }
        }
        ListRow {
            iconName: "moon"
            tint: KodosiTheme.tileGraphite
            title: qsTr("Keep terminals dark")

            KSwitch {
                Accessible.id: objectName
                Accessible.name: qsTr("Keep terminals dark")
                checked: Models.Appearance.keepsTerminalsDark
                objectName: "settings.keepTerminalsDark"

                onToggled: {
                    const wanted = checked;
                    checked = Qt.binding(() => Models.Appearance.keepsTerminalsDark);
                    Models.Appearance.setKeepsTerminalsDark(wanted);
                }
            }
        }
        ListRow {
            iconName: "title"
            tint: KodosiTheme.tileBlue
            title: qsTr("Title")

            SegmentedPill {
                compact: true
                identifier: "settings.terminal.title"
                options: [
                    { value: false, label: qsTr("Name") },
                    { value: true, label: qsTr("Summary") }
                ]
                currentValue: Models.Appearance.summaryFirst
                onActivated: value => Models.Appearance.setSummaryFirst(value)
            }
        }
        ListRow {
            iconName: "wind"
            tint: KodosiTheme.tileTeal
            title: qsTr("Reduce motion")
            subtitle: Models.Appearance.systemReducesMotion ? qsTr("On in the system settings") : ""

            KSwitch {
                Accessible.id: objectName
                Accessible.name: qsTr("Reduce motion")
                checked: Models.Appearance.reduceMotion
                enabled: !Models.Appearance.systemReducesMotion
                objectName: "settings.reduceMotion"

                onToggled: {
                    const wanted = checked;
                    checked = Qt.binding(() => Models.Appearance.reduceMotion);
                    Models.Appearance.setReducesMotion(wanted);
                }
            }
        }
        ListRow {
            iconName: "text-format"
            tint: KodosiTheme.tileBlue
            title: qsTr("Font")

            KTextField {
                id: family

                Accessible.id: objectName
                Accessible.name: qsTr("Terminal font")
                Layout.preferredWidth: 220
                Layout.preferredHeight: 30
                objectName: "panel.settingsView.family"
                text: Models.DesktopSettings.fontFamily
            }
        }
        ListRow {
            iconName: "text-size"
            tint: KodosiTheme.tileTeal
            title: qsTr("Size")

            KSpinBox {
                id: size

                Accessible.id: objectName
                Accessible.name: qsTr("Terminal font size")
                from: 8
                objectName: "panel.settingsView.size"
                to: 32
                value: Models.DesktopSettings.fontSize
            }
        }
        ListRow {
            iconName: "line-height"
            tint: KodosiTheme.tilePurple
            title: qsTr("Line height")

            KSpinBox {
                id: lineHeight

                Accessible.id: objectName
                Accessible.name: qsTr("Terminal line height")
                editable: false
                from: 80
                objectName: "panel.settingsView.lineHeight"
                stepSize: 5
                to: 200
                value: root.storedLineHeight
                textFromValue: value => (value / 100).toFixed(2)
            }
        }
    }
    ListGroup {
        Layout.fillWidth: true

        ListRow {
            iconName: "ibeam"
            tint: KodosiTheme.tileOrange
            title: qsTr("Cursor")

            SegmentedPill {
                compact: true
                identifier: "panel.settingsView.cursor"
                options: [
                    { value: 0, label: qsTr("Block") },
                    { value: 1, label: qsTr("Bar") },
                    { value: 2, label: qsTr("Underline") }
                ]
                currentValue: root.cursorStyle
                onActivated: value => root.cursorStyle = value
            }
        }
        ListRow {
            iconName: "ibeam"
            tint: KodosiTheme.tileAmber
            title: qsTr("Blink the cursor")

            KSwitch {
                id: blink

                Accessible.id: objectName
                Accessible.name: qsTr("Blink the cursor")
                checked: Models.DesktopSettings.cursorBlink
                objectName: "panel.settingsView.blink"
            }
        }
        ListRow {
            iconName: "to-top"
            tint: KodosiTheme.tileGreen
            title: qsTr("Scrollback")
            subtitle: qsTr("Lines kept for each terminal")

            KSpinBox {
                id: scrollback

                Accessible.id: objectName
                Accessible.name: qsTr("Scrollback lines")
                implicitWidth: 150
                from: 100
                objectName: "panel.settingsView.scrollback"
                stepSize: 1000
                to: 100000
                value: Models.DesktopSettings.scrollbackLines
            }
        }
    }
    RowLayout {
        Layout.fillWidth: true
        spacing: 8

        PlainLabel {
            Layout.fillWidth: true
            color: KodosiTheme.danger
            font.pixelSize: KodosiTheme.fontFootnote
            text: Models.DesktopSettings.settingsError
            wrapMode: Text.WordWrap
        }
        KButton {
            Accessible.id: objectName
            objectName: "panel.settingsView.reset"
            text: qsTr("Defaults")
            variant: KButton.Ghost

            onClicked: Models.DesktopSettings.resetTerminal()
        }
        KButton {
            variant: KButton.Ghost
            text: qsTr("Revert")
            visible: root.changed
            onClicked: root.revert()
        }
        KButton {
            Accessible.id: objectName
            objectName: "panel.settingsView.apply-terminal-settings"
            variant: KButton.Primary
            visible: root.changed
            text: qsTr("Apply")

            onClicked: Models.DesktopSettings.apply(family.text, size.value, root.cursorStyle, lineHeight.value / 100, scrollback.value, blink.checked)
        }
    }
    ListGroup {
        Layout.fillWidth: true
        footer: qsTr("A session on a new branch gets its own folder. When the session ends, Kodosi deletes it if nothing changed.")

        ListRow {
            iconName: "branch"
            tint: KodosiTheme.tilePink
            title: qsTr("Branch folders")
            subtitle: Models.DesktopSettings.branchFolder || qsTr("Beside the repository")

            KButton {
                Accessible.id: objectName
                objectName: "panel.settingsView.branchFolder.reset"
                compact: true
                text: qsTr("Beside the repository")
                variant: KButton.Ghost
                visible: Models.DesktopSettings.branchFolder.length > 0

                onClicked: Models.DesktopSettings.setBranchFolder("")
            }
            KButton {
                Accessible.id: objectName
                objectName: "panel.settingsView.branchFolder"
                compact: true
                text: qsTr("Choose…")

                onClicked: Models.DesktopFiles.requestDirectory("branches", Models.DesktopSettings.branchFolder || Models.DesktopSettings.effectiveWorkingDirectory)
            }
        }
    }
    Connections {
        function onDirectoryPicked(purpose: string, path: string) {
            if (purpose === "branches")
                Models.DesktopSettings.setBranchFolder(path);
        }

        target: Models.DesktopFiles
    }
}
