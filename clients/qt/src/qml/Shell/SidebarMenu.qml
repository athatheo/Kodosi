pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

AbstractButton {
    id: root

    property bool selected: false
    property bool wide: false
    property bool notesOffered: false
    property int size: 34
    property bool opensRight: false
    readonly property bool lit: hovered || menu.visible || selected

    signal aboutRequested
    signal notesRequested
    signal machinesRequested
    signal resumeRequested
    signal startRequested

    function start(agent: string, account: string): void {
        menu.dismiss()
        Models.DesktopSettings.lastComputer = ""
        Models.Launcher.chooseAgent(agent)
        Models.Launcher.choose("account", agent, account)
        root.startRequested()
    }

    implicitWidth: wide ? 120 : size
    implicitHeight: size
    hoverEnabled: true
    activeFocusOnTab: true
    scale: pressed ? (wide ? 0.97 : 0.95) : 1
    objectName: "sidebar.menu"
    Accessible.id: objectName
    Accessible.name: qsTr("Menu")
    ToolTip.visible: !wide && hovered && !menu.visible
    ToolTip.text: Accessible.name
    ToolTip.delay: Tip.delay
    onClicked: {
        if (menu.visible)
            menu.close()
        else
            menu.open()
    }

    Behavior on scale { NumberAnimation { duration: KodosiTheme.motionHover; easing.type: Easing.OutCubic } }

    background: Bezel {
        radius: KodosiTheme.radiusMd
        quiet: true
        pressed: root.pressed
        fill: KodosiTheme.buttonFace(root.lit)
    }
    contentItem: Item {
        KIcon {
            anchors.centerIn: parent
            visible: !root.wide
            width: 17
            height: 17
            name: "app-menu"
            color: root.lit ? KodosiTheme.ink : KodosiTheme.inkMuted
        }
        RowLayout {
            anchors.fill: parent
            visible: root.wide
            spacing: 7

            KIcon {
                Layout.leftMargin: 12
                Layout.preferredWidth: KodosiTheme.scaled(14)
                Layout.preferredHeight: KodosiTheme.scaled(14)
                name: "app-menu"
                color: KodosiTheme.ink
            }
            PlainLabel {
                Layout.fillWidth: true
                Layout.rightMargin: Models.People.incoming.length > 0 ? 0 : 10
                text: qsTr("Menu")
                color: KodosiTheme.ink
                font.weight: Font.DemiBold
                elide: Text.ElideRight
            }
            CountBadge {
                Layout.rightMargin: 10
                count: Models.People.incoming.length
            }
        }
    }

    CountBadge {
        visible: !root.wide && Models.People.incoming.length > 0
        x: parent.width - width + 5
        y: -5
        count: Models.People.incoming.length
    }
    KFocusIndicator { active: root.visualFocus }

    Connections {
        target: Models.Launcher
        enabled: menu.visible

        function onUsageSourcesChanged() {
            Models.Launcher.refreshUsage()
        }
    }

    KMenu {
        id: menu

        x: root.opensRight ? 0 : root.width - width
        y: -height - 6
        minimumWidth: 224
        cascade: true
        closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutsideParent
        transformOrigin: root.opensRight ? Popup.BottomLeft : Popup.BottomRight
        onAboutToShow: {
            Models.Launcher.refresh(false)
            Models.Launcher.refreshUsage()
        }

        KMenuItem {
            text: qsTr("Machines")
            iconName: "machines"
            objectName: "sidebar.machines"
            onTriggered: root.machinesRequested()
        }
        KMenuItem {
            visible: root.notesOffered
            height: visible ? implicitHeight : 0
            text: qsTr("Notes")
            iconName: "notes"
            hint: Models.Shortcuts.hints.notes
            objectName: "sidebar.notes"
            onTriggered: root.notesRequested()
        }
        UsageMenu {
            onStartRequested: (agent, account) => root.start(agent, account)
        }
        KMenuItem {
            text: qsTr("Friends")
            iconName: "friends"
            badge: Models.People.incoming.length
            objectName: "sidebar.people"
            onTriggered: Models.DesktopState.activeView = Models.DesktopState.People
        }
        KMenuItem {
            text: qsTr("Resume a conversation")
            iconName: "history"
            objectName: "sidebar.resume"
            onTriggered: root.resumeRequested()
        }
        MenuSeparator { contentItem: Rectangle { implicitHeight: 1; color: KodosiTheme.hairline } }
        KMenuItem {
            text: qsTr("Settings")
            iconName: "settings"
            hint: Models.Shortcuts.hints.settings
            objectName: "sidebar.settings"
            onTriggered: Models.DesktopState.activeView = Models.DesktopState.Settings
        }
        KMenuItem {
            text: qsTr("About Kodosi")
            iconName: "about"
            objectName: "sidebar.about"
            onTriggered: root.aboutRequested()
        }
        MenuSeparator {
            visible: Models.Account.signedIn
            height: visible ? implicitHeight : 0
            contentItem: Rectangle { implicitHeight: 1; color: KodosiTheme.hairline }
        }
        KMenuItem {
            visible: Models.Account.signedIn
            height: visible ? implicitHeight : 0
            text: qsTr("Sign out…")
            iconName: "leave"
            objectName: "sidebar.signOut"
            onTriggered: signOut.open()
        }
    }
    SignOutDialog {
        id: signOut
    }
}
