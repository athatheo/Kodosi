pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts

/// These controls remain usable if Code stops rendering. Only the person can start a second retry.
Rectangle {
    id: root

    required property string sessionId
    required property string run
    required property Look look
    required property var target
    /// The page lies here. It outlives this place by the moment in which it writes what was typed last.
    property CodePage page: null
    property var pending: null
    property bool tried: false
    property bool restarting: false
    property bool failed: false

    signal closeRequested()

    color: look.surface

    function accept(): void {
        if (pending && page)
            page.present(pending, true);
    }

    function open(): void {
        page = DocumentViews.code.createObject(DocumentViews.parking,
            { sessionId: sessionId, run: run, look: look, target: target, place: place }) as CodePage;
    }
    /// The page writes what was typed last and goes.
    function release(): void {
        if (page)
            page.place = null;
        page = null;
        pending = null;
    }
    function stopped(): void {
        if (!tried && !pending && visible && Window.active && page?.activeFocus)
            keyHolder.forceActiveFocus();
        else
            keyHolder.focus = false;
        release();
        restarting = !tried;
        tried = true;
        failed = true;
    }
    function reopen(): void {
        failed = false;
        restarting = false;
        open();
    }

    onLookChanged: if (page) page.look = look
    onTargetChanged: if (page) page.target = target
    // A later run of the session gets a page of its own. A canvas that closes has no run any more.
    onRunChanged: {
        release();
        tried = false;
        failed = false;
        restarting = false;
        if (run.length > 0)
            open();
    }
    Component.onCompleted: if (run.length > 0) open()
    Component.onDestruction: release()

    Connections {
        function onPending(location: var): void {
            root.pending = location;
        }
        function onStopped(): void {
            root.stopped();
        }
        function onReadyChanged(): void {
            if (root.page.ready && root.page.visible && keyHolder.activeFocus)
                root.page.forceActiveFocus();
        }

        target: root.page
    }

    // Keep focus through an automatic retry only if nobody took it in between.
    Item {
        id: keyHolder

        readonly property double reveal: root.target?.at ?? 0
        onRevealChanged: focus = false
        onActiveFocusChanged: if (!activeFocus) focus = false
        onVisibleChanged: if (!visible) focus = false
    }

    Timer {
        interval: 900
        running: root.restarting && root.visible && KodosiTheme.shown
        onTriggered: root.reopen()
    }
    Item {
        id: place

        anchors.fill: parent
    }
    Spinner {
        anchors.centerIn: parent
        size: 18
        visible: root.restarting || (!root.failed && !root.page?.ready)
    }

    Loader {
        anchors.fill: parent
        anchors.margins: 16
        active: root.failed && !root.restarting
        sourceComponent: ColumnLayout {
            spacing: 12

            Item { Layout.fillHeight: true }
            KIcon {
                Layout.alignment: Qt.AlignHCenter
                size: KodosiTheme.scaled(24)
                name: "code"
                color: root.look.inkMuted
            }
            PlainLabel {
                wraps: true
                horizontalAlignment: Text.AlignHCenter
                font.pixelSize: KodosiTheme.fontHeadline
                font.weight: Font.DemiBold
                text: qsTr("Code stopped responding")
                color: root.look.ink
            }
            PlainLabel {
                wraps: true
                maximumLineCount: 4
                horizontalAlignment: Text.AlignHCenter
                color: root.look.inkMuted
                text: qsTr("Recent typing may be missing.")
            }
            KeyRow {
                Layout.alignment: Qt.AlignHCenter
                Layout.maximumWidth: room
                room: parent.width

                KButton {
                    Layout.fillWidth: true
                    compact: true
                    terminalLook: root.look
                    text: qsTr("Close")
                    onClicked: root.closeRequested()
                }
                KButton {
                    Layout.fillWidth: true
                    compact: true
                    terminalLook: root.look
                    variant: KButton.Primary
                    text: qsTr("Reopen Code")
                    onClicked: root.reopen()
                }
            }
            Item { Layout.fillHeight: true }
        }
    }
}
