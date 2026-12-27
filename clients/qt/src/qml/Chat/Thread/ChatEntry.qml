import Kodosi 1.0
import QtQuick

/// A row of a thread. It moves in when it comes, and its words have a menu.
Item {
    id: root

    required property int index
    required property var modelData
    /// What someone can copy, quote and write again.
    property string words: ""
    property string reportKind: ""
    readonly property bool hasMenu: words.length > 0 || reportKind.length > 0
    property Look look: KodosiTheme.look
    property real gap: 0
    property real side: 0
    property alias view: body.sourceComponent
    readonly property ChatList list: ListView.view as ChatList
    readonly property bool found: index === list?.foundRow
    readonly property bool pointed: hover.hovered

    function openMenu(x: real, y: real): void {
        list.menuRequested(root, words, reportKind, x, y);
    }

    width: list ? list.width - list.leftMargin - list.rightMargin : 0
    height: gap + body.height
    transformOrigin: Item.Bottom
    activeFocusOnTab: hasMenu
    Keys.onPressed: event => {
        if (!hasMenu || (event.key !== Qt.Key_Menu && !(event.key === Qt.Key_F10 && (event.modifiers & Qt.ShiftModifier))))
            return;
        openMenu(side + 12, Math.min(height, 32));
        event.accepted = true;
    }
    ListView.onAdd: if (list.settled && !list.paused) arrive.restart()

    ParallelAnimation {
        id: arrive

        NumberAnimation { target: root; property: "opacity"; from: 0; to: 1; duration: KodosiTheme.motionFade }
        NumberAnimation { target: root; property: "scale"; from: 0.97; to: 1; duration: KodosiTheme.motionSpring; easing.type: Easing.OutCubic }
    }
    Rectangle {
        x: root.side - 7
        y: root.gap
        width: 2
        height: body.height
        color: root.look.accentStrong
        visible: root.found || root.activeFocus
    }
    TapHandler {
        enabled: root.hasMenu
        acceptedButtons: Qt.RightButton
        onTapped: point => root.openMenu(point.position.x, point.position.y)
    }
    Loader {
        id: body

        x: root.side
        y: root.gap
        width: root.width - 2 * root.side

        HoverHandler { id: hover }
    }
}
