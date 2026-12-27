pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// A thread with its search, the menu of its messages and the way back to its end.
Item {
    id: root

    required property Models.KeyedList thread
    /// The parts of a row that hold what someone looks for, and how one of them opens.
    required property var hitsOf
    required property var reveal
    required property bool draftable
    required property string draft
    property bool shown: visible
    property Look look: KodosiTheme.look
    property Look keyLook: null
    property real column: width - 16
    /// The found row is there. A part of it that opens now can still ask for the middle.
    property bool locating: false
    readonly property string foundPart: findBar.matchTarget
    property alias list: rows

    signal draftWritten(string words)
    signal findEnded()

    function find(): void {
        findBar.find();
    }
    function toEnd(): void {
        rows.toEnd();
    }
    /// Lets go of the message that the menu is open for.
    function discardMenu(): void {
        (menu.item as ChatMessageMenu)?.discard();
    }
    function open(where: var): void {
        discardMenu();
        if (findBar.visible)
            findBar.close();
        rows.open(where);
    }
    function showFound(): void {
        if (!findBar.visible || findBar.matchRow < 0)
            return;
        rows.forceLayout();
        rows.positionViewAtIndex(findBar.matchRow, ListView.Center);
        locating = true;
    }
    function centre(part: Item): void {
        if (!locating)
            return;
        locating = false;
        if (rows.moving)
            return;
        rows.forceLayout();
        const top = part.mapToItem(rows.contentItem, 0, 0).y;
        const margin = Math.max(8, (rows.height - part.height) / 2);
        rows.contentY = Math.max(rows.originY, Math.min(top - margin, rows.lowest));
    }

    Accessible.role: Accessible.List
    onShownChanged: if (!shown) discardMenu()

    ChatFindBar {
        id: findBar

        anchors.top: parent.top
        anchors.horizontalCenter: parent.horizontalCenter
        width: root.column
        look: root.look
        thread: root.thread
        hitsOf: root.hitsOf
        onClosed: {
            // What the search showed last is what someone reads now.
            if (!rows.following)
                rows.note();
            root.findEnded();
        }
        onCurrentHitChanged: {
            root.locating = false;
            if (!currentHit)
                return;
            rows.hold();
            root.reveal(root.thread.value(currentHit.row), currentHit.target);
            Qt.callLater(root.showFound);
        }
    }
    Later {
        id: menu
        sourceComponent: ChatMessageMenu {
            draftable: root.draftable
            draft: root.draft
            onWriteDraft: words => root.draftWritten(words)
            onFindRequested: root.find()
        }
    }
    ChatList {
        id: rows

        anchors.fill: parent
        anchors.topMargin: findBar.visible ? findBar.height + 4 : 0
        thread: root.thread
        paused: !root.shown || findBar.visible
        foundRow: findBar.matchRow
        onMenuRequested: (row, words, kind, x, y) => (menu.made() as ChatMessageMenu).showFor(row, words, kind, x, y)
    }
    LatestKey {
        shown: !rows.following && !rows.atYEnd
        terminalLook: root.keyLook
        onClicked: rows.toEnd()
    }
}
