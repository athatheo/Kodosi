pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// These controls remain usable if Code stops rendering. Only the person can start a second retry.
Rectangle {
    id: root

    required property string sessionId
    required property string run
    required property Look look
    required property var target
    readonly property CodePage page: loader.item as CodePage
    property var pending: null
    property bool tried: false
    property bool failed: false
    property bool plain: false
    property string preview: ""
    property var draft: null
    readonly property string readable: draft?.text ?? preview

    signal closeRequested()

    color: look.surface

    function accept(): void {
        if (pending && page)
            page.present(pending, true);
    }

    function stopped(): void {
        pending = null;
        failed = true;
        if (tried) {
            draft = Models.Canvas.codeDraft(sessionId);
        } else {
            tried = true;
            retry.start();
        }
    }
    function reopen(): void {
        plain = false;
        draft = null;
        failed = false;
    }

    Timer {
        id: retry

        interval: 900
        onTriggered: root.reopen()
    }
    Loader {
        id: loader

        anchors.fill: parent
        active: !root.failed
        sourceComponent: CodePage {
            sessionId: root.sessionId
            run: root.run
            look: root.look
            target: root.target
            onPending: target => root.pending = target
            onPreview: text => root.preview = text
            onStopped: root.stopped()
        }
    }
    Spinner {
        anchors.centerIn: parent
        size: 18
        visible: retry.running || (!root.failed && !root.page?.ready)
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 16
        spacing: 12
        visible: root.failed && !retry.running

        Item { Layout.fillHeight: true; visible: !root.plain }
        KIcon {
            Layout.alignment: Qt.AlignHCenter
            size: KodosiTheme.scaled(24)
            name: "code"
            color: root.look.inkMuted
            visible: !root.plain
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
            text: root.draft?.path ? qsTr("The last draft of %1 is in memory. Recent typing may be missing.").arg(root.draft.path)
                                  : qsTr("Recent typing may be missing.")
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
                text: qsTr("Plain text")
                visible: !root.plain && root.readable.length > 0
                onClicked: root.plain = true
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
        Item { Layout.fillHeight: true; visible: !root.plain }
        KScrollView {
            Layout.fillHeight: true
            Layout.fillWidth: true
            visible: root.plain
            contentWidth: availableWidth
            clip: true

            KTextArea {
                readOnly: true
                look: root.look
                font.family: "monospace"
                text: root.plain ? root.readable : ""
                Accessible.name: qsTr("Plain text")
            }
        }
    }
}
