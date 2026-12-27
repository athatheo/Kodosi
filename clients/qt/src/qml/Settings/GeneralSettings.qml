pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

ColumnLayout {
    id: root

    readonly property var sharing: Models.ScreenSharing.sharing
    readonly property bool looked: visible && Window.active

    spacing: 18

    onLookedChanged: if (looked) Models.ScreenSharing.refresh()

    ListGroup {
        Layout.fillWidth: true
        title: qsTr("Look")

        ListRow {
            iconName: "appearance"
            tint: KodosiTheme.tileGraphite
            title: qsTr("Appearance")

            SegmentedPill {
                compact: true
                options: [
                    { value: "system", label: qsTr("Auto") },
                    { value: "light", label: qsTr("Light"), icon: "sun" },
                    { value: "dark", label: qsTr("Dark"), icon: "moon" }
                ]
                currentValue: Models.DesktopSettings.appearance
                onActivated: value => Models.DesktopSettings.appearance = value
            }
        }
        ListRow {
            iconName: "text-size"
            tint: KodosiTheme.tileTeal
            title: qsTr("Text size")

            SegmentedPill {
                compact: true
                options: [
                    { value: "small", label: qsTr("Small") },
                    { value: "normal", label: qsTr("Normal") },
                    { value: "large", label: qsTr("Large") },
                    { value: "larger", label: qsTr("Larger") }
                ]
                currentValue: Models.DesktopSettings.textSize
                onActivated: value => Models.DesktopSettings.textSize = value
            }
        }
        ListRow {
            iconName: "text-format"
            tint: KodosiTheme.tileGraphite
            title: qsTr("App font")

            SegmentedPill {
                compact: true
                options: [
                    { value: "system", label: qsTr("System") },
                    { value: "kodosi", label: "Kodosi" }
                ]
                currentValue: Models.DesktopSettings.appFont
                onActivated: value => Models.DesktopSettings.appFont = value
            }
        }
        SwitchRow {
            iconName: "wave"
            tint: KodosiTheme.tilePurple
            title: qsTr("Reduce motion")
            subtitle: Models.Appearance.systemReducesMotion ? qsTr("On in the system settings") : ""
            enabled: !Models.Appearance.systemReducesMotion
            on: Models.Appearance.reduceMotion
            onSwitched: wanted => Models.DesktopSettings.reducesMotion = wanted
        }
    }
    ListGroup {
        Layout.fillWidth: true
        title: qsTr("Language and window")

        ListRow {
            iconName: "language"
            tint: KodosiTheme.tileTeal
            title: qsTr("Language")
            subtitle: Models.DesktopSettings.nextLanguage.length > 0
                ? qsTr("Quit and reopen Kodosi to switch to %1.").arg(Models.DesktopSettings.nextLanguage) : ""

            KPicker {
                values: [{ value: "", label: qsTr("Same as the system") }].concat(Models.DesktopSettings.languages)
                current: Models.DesktopSettings.language
                onPicked: value => Models.DesktopSettings.language = value
            }
        }
        SwitchRow {
            iconName: "window"
            tint: KodosiTheme.tileBlue
            title: qsTr("Keep running when the window closes")
            subtitle: !Models.DesktopSettings.keepRunning ? qsTr("Closing the window quits Kodosi.")
                : Models.Tray.available ? qsTr("Your sessions keep running, and Kodosi stays in the system tray.")
                : qsTr("Your sessions keep running. Open Kodosi again to see them.")
            on: Models.DesktopSettings.keepRunning
            onSwitched: wanted => Models.DesktopSettings.keepRunning = wanted
        }
        SwitchRow {
            iconName: "sidebar"
            tint: KodosiTheme.tileBlue
            title: qsTr("Group unread sessions below Projects")
            on: Models.Stage.groupsUnreads
            onSwitched: wanted => Models.Stage.groupsUnreads = wanted
        }
        SwitchRow {
            iconName: "canvas"
            tint: KodosiTheme.tileOrange
            title: qsTr("Open the canvas by itself")
            subtitle: Models.DesktopSettings.opensCanvas
                ? qsTr("The canvas opens when an agent shows or changes something on it, unless you closed it.")
                : qsTr("You open the canvas yourself. Its keys show what is new.")
            wholeSubtitle: true
            on: Models.DesktopSettings.opensCanvas
            onSwitched: wanted => Models.DesktopSettings.opensCanvas = wanted
        }
    }
    ListGroup {
        Layout.fillWidth: true
        visible: Models.CanvasWeb.available
        title: qsTr("Code")

        SwitchRow {
            iconName: "code"
            tint: KodosiTheme.tileOrange
            title: qsTr("Show Code in Canvas")
            on: Models.DesktopSettings.showsCode
            onSwitched: wanted => Models.DesktopSettings.showsCode = wanted
        }
        SwitchRow {
            visible: Models.DesktopSettings.showsCode
            iconName: "code"
            tint: KodosiTheme.tileBlue
            title: qsTr("Jump with language servers")
            subtitle: Models.DesktopSettings.codeServers
                ? qsTr("Jumps are exact. The server starts at your first jump and can take gigabytes of memory in a large project.")
                : qsTr("Jumps list possible matches by name. No server starts.")
            wholeSubtitle: true
            on: Models.DesktopSettings.codeServers
            onSwitched: wanted => Models.DesktopSettings.codeServers = wanted
        }
    }
    ListGroup {
        Layout.fillWidth: true
        title: qsTr("This computer")

        SwitchRow {
            iconName: "bell"
            tint: KodosiTheme.tileOrange
            title: qsTr("Notifications")
            subtitle: qsTr("When an agent needs you, finishes or fails")
            on: Models.DesktopSettings.notifies
            onSwitched: wanted => Models.DesktopSettings.notifies = wanted
        }
        SwitchRow {
            visible: root.sharing.available === true
            iconName: "display"
            tint: KodosiTheme.tileBlue
            title: qsTr("Let my other devices see and control this computer")
            subtitle: qsTr("Kodosi shows who is watching and lets you stop it.")
            wholeSubtitle: true
            on: root.sharing.allowed === true
            onSwitched: wanted => Models.ScreenSharing.allow(wanted)
        }
        ListRow {
            visible: root.sharing.available === true && root.sharing.allowed === true && !!root.sharing.access
                && (root.sharing.access.screen === false || root.sharing.access.input === false)
            iconName: "shield-check"
            tint: KodosiTheme.tileGreen
            title: qsTr("Allow on this computer")

            KButton {
                compact: true
                text: qsTr("Allow…")

                onClicked: Models.ScreenSharing.allow(true)
            }
        }
    }
    ProblemNote {
        Layout.fillWidth: true
        text: root.sharing.available === true ? Models.ScreenSharing.problem : ""
    }
    ListGroup {
        Layout.fillWidth: true
        title: qsTr("About")

        ListRow {
            iconName: "about"
            tint: KodosiTheme.tileBlue
            title: qsTr("Version %1").arg(Qt.application.version)
        }
        SwitchRow {
            iconName: "download"
            tint: KodosiTheme.tileGreen
            title: qsTr("Update automatically")
            subtitle: Models.DesktopSettings.updatesAutomatically
                ? qsTr("Kodosi installs updates while nobody is using it.")
                : qsTr("Kodosi installs updates when you restart it.")
            on: Models.DesktopSettings.updatesAutomatically
            onSwitched: wanted => Models.DesktopSettings.updatesAutomatically = wanted
        }
        ListRow {
            id: linkRow

            leading: Flow {
                width: linkRow.width - 24
                spacing: 18

                Repeater {
                    model: [
                        { page: "privacy", title: qsTr("Privacy policy") },
                        { page: "terms", title: qsTr("Terms of use") },
                        { page: "support", title: qsTr("Support") }
                    ]

                    KKey {
                        id: link

                        required property var modelData

                        Accessible.name: modelData.title
                        Accessible.role: Accessible.Link
                        underlined: true
                        padding: 0
                        bottomPadding: 6
                        topPadding: 6

                        contentItem: Row {
                            spacing: 6

                            PlainLabel {
                                text: link.modelData.title
                                color: link.hovered ? KodosiTheme.accentStrong : KodosiTheme.ink
                                font.weight: Font.Medium

                                Behavior on color { ColorAnimation { duration: KodosiTheme.motionHover } }
                            }
                            KIcon {
                                anchors.verticalCenter: parent.verticalCenter
                                size: KodosiTheme.scaled(11)
                                name: "open"
                                color: KodosiTheme.inkFaint
                            }
                        }

                        onClicked: Qt.openUrlExternally("https://kodosi.com/" + modelData.page)
                    }
                }
            }
        }
    }
}
