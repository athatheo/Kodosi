pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

KPopover {
    id: root

    readonly property bool offered: Models.Account.signedIn && Models.Devices.localDeviceEnrolled && Models.CanvasWeb.available
    // The window's own title bar stays usable over the page, as a Mac's window buttons do, so the page
    // leaves it uncovered and does not hold the window modal: the app under the page waits anyway.
    property bool keepsTitleBar: false
    // What had the keyboard when the page rose, when that is a part of the app. A menu that had it is gone when the
    // page goes down, and then Qt gives the keyboard back as it does after every popover, once the page has fallen.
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
    // Qt's dim would lie over the title bar too, so the page dims the part of the window that it covers.
    dim: false
    focus: true
    // While the page falls, the app already takes what the person types or pastes next.
    covers: opened || (visible && !before)
    // Escape belongs to the page, which closes its own menu with it before it asks to be lowered.
    closePolicy: Popup.NoAutoClose
    objectName: "panel.notes"
    background: Rectangle {
        color: KodosiTheme.dim
        opacity: root.opened ? 1 : 0

        Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade } }
    }
    enter: null
    // The page falls for this long after it hears that it is lowered.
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
            // Chromium drops the keys that come before the page is ready, so until then the sheet takes them.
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
