pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

Window {
    id: root

    readonly property bool offered: Models.Notes.open && Models.CanvasWeb.available
    readonly property bool drawsTitleBar: Qt.platform.os === "windows"

    function open(): void {
        if (!root.offered)
            return;
        page.active = true;
        if (root.visibility === Window.Minimized)
            root.showNormal();
        else
            root.show();
        root.raise();
        root.requestActivate();
    }
    function toggle(): void {
        if (root.active)
            root.hide();
        else
            root.open();
    }

    // The width from which the page of notes/views/kit lays its paper on a desk.
    color: width >= 672 ? KodosiTheme.surface : KodosiTheme.lifted
    flags: drawsTitleBar
        ? Qt.Window | Qt.ExpandedClientAreaHint | Qt.NoTitleBarBackgroundHint | Qt.CustomizeWindowHint
        : Qt.Window
    objectName: "window.notes"
    title: qsTr("My notes")
    // QML makes a window that is declared inside another one transient for it: it stays above that one and shows only with it.
    transientParent: null
    visible: false

    // A closed window loses its native window, and with it the frame that Windows needs.
    onClosing: close => {
        close.accepted = false;
        root.hide();
    }
    onOfferedChanged: {
        if (root.offered)
            return;
        page.active = false;
        root.hide();
    }

    Loader {
        id: page

        anchors.fill: parent
        anchors.topMargin: root.drawsTitleBar ? KodosiTheme.titleBarHeight : 0
        active: false
        focus: true
        sourceComponent: NotesPage {
            backgroundColor: root.color
            focus: ready
            up: root.visible
        }
    }
    Item {
        visible: root.drawsTitleBar
        anchors.left: parent.left
        anchors.right: parent.right
        height: KodosiTheme.titleBarHeight

        DragHandler {
            target: null
            onActiveChanged: if (active) root.startSystemMove()
        }
        TapHandler {
            onDoubleTapped: root.visibility === Window.Maximized ? root.showNormal() : root.showMaximized()
        }
        Row {
            anchors.right: parent.right
            anchors.rightMargin: KodosiTheme.frameInset
            anchors.verticalCenter: parent.verticalCenter
            spacing: 4

            KIconButton {
                glyph: "pin"
                active: Models.DesktopState.notesOnTop
                activeFocusOnTab: false
                focusPolicy: Qt.NoFocus
                objectName: "notes.pin"
                Accessible.id: objectName
                Accessible.name: qsTr("Keep on top")
                onClicked: Models.DesktopState.notesOnTop = !Models.DesktopState.notesOnTop
            }
            WindowControls {}
        }
    }
    Timer {
        interval: 300000
        running: page.active && !root.visible
        onTriggered: page.active = false
    }
    Connections {
        // A page shows the notebook that it opened, so another notebook gets a new page.
        function onNotebookChanged() {
            if (!page.active)
                return;
            page.active = false;
            page.active = root.offered && root.visible;
        }

        target: Models.Notes
    }
    Shortcut {
        sequences: Models.Shortcuts.keys.notes
        onActivated: root.toggle()
    }
    Shortcut {
        sequences: Models.Shortcuts.keys.close
        onActivated: root.hide()
    }
}
