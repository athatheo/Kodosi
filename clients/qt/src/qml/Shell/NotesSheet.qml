pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

KPopover {
    id: root

    readonly property bool offered: Models.Account.signedIn && Models.Devices.localDeviceEnrolled && Models.CanvasWeb.available
    property bool keepsTitleBar: false
    property Item before: null

    function toggle(): void {
        if (root.opened) {
            root.lower();
        } else if (root.offered) {
            const held = ApplicationWindow.window.activeFocusItem;
            root.before = root.partOfApp(held) ? held : null;
            page.active = true;
            root.open();
        }
    }
    function partOfApp(item: Item): bool {
        for (let at = item; at; at = at.parent) {
            if (at === ApplicationWindow.contentItem)
                return true;
        }
        return false;
    }
    function lower(): void {
        if (!root.opened)
            return;
        root.before = root.activeFocus && root.before?.visible ? root.before : null;
        root.before?.forceActiveFocus(Qt.PopupFocusReason);
        root.close();
    }

    parent: Overlay.overlay
    y: keepsTitleBar ? KodosiTheme.titleBarHeight : 0
    width: parent ? parent.width : 0
    height: parent ? parent.height - y : 0
    modal: !keepsTitleBar
    dim: false
    focus: true
    covers: opened || (visible && !before)
    closePolicy: Popup.NoAutoClose
    objectName: "panel.notes"
    background: Rectangle {
        color: KodosiTheme.dim
        opacity: root.opened ? 1 : 0

        Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade } }
    }
    enter: null
    exit: Transition {
        PauseAnimation { duration: 200 }
    }

    onOfferedChanged: {
        if (root.offered)
            return;
        page.active = false;
        root.lower();
    }

    contentItem: Loader {
        id: page

        active: false
        focus: true
        Accessible.role: Accessible.Dialog
        Accessible.name: qsTr("My notes")
        Keys.enabled: !((page.item as NotesPage)?.ready ?? false)
        Keys.onEscapePressed: root.lower()
        sourceComponent: NotesPage {
            focus: ready
            up: root.opened
            onLowerRequested: root.lower()
        }
    }

    Timer {
        interval: 300000
        running: page.active && !root.visible
        onTriggered: page.active = false
    }
    Shortcut {
        enabled: root.visible
        sequences: Models.Shortcuts.keys.notes
        onActivated: root.toggle()
    }
    Connections {
        function onDialogsDismissed() {
            root.lower();
        }

        target: Models.DesktopState
    }
}
