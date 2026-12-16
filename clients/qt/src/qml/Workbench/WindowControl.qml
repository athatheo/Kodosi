pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Item {
    id: root

    required property string sessionId
    required property var session
    readonly property var control: Models.Canvas.desktopWindows[sessionId] || ({})
    readonly property bool remote: session.kind === "remote" || !!control.computer
    readonly property bool presenting: session.isOwner === true && !!control.run
    readonly property bool watchable: presenting && remote && control.watchable === true
        && ["agent", "human", "paused", "pausing", "live"].includes(control.phase)
    readonly property string run: control.run || ""

    implicitHeight: presenting ? strip.implicitHeight + 8 : 0
    onWatchableChanged: if (!watchable) watch.close()
    onRunChanged: watch.close()
    onSessionIdChanged: watch.close()

    function send(action: string): void {
        const request = { "do": action, run: run };
        if (action !== "stop")
            request.generation = control.generation;
        Models.Canvas.desktopIntent(sessionId, request);
    }

    function caption(): string {
        if (control.phase === "human" || control.phase === "live")
            return control.mine ? qsTr("You") : control.driver || qsTr("Another device");
        if (control.phase === "paused")
            return qsTr("Paused");
        const actor = session.dosi ? "Dosi" : Models.DesktopSettings.agentLabel(session.program || "");
        switch (control.result) {
        case "verified": return qsTr("%1 · Verified").arg(actor);
        case "unchanged": return qsTr("%1 · Already set").arg(actor);
        case "observed": return qsTr("%1 · Window read").arg(actor);
        case "sent": return qsTr("%1 · Input sent").arg(actor);
        case "not_observed":
        case "outcome_unknown":
        case "stale_view": return qsTr("%1 · Not confirmed").arg(actor);
        }
        switch (control.activity) {
        case "inspect": return qsTr("%1 · Reading").arg(actor);
        case "wait": return qsTr("%1 · Checking…").arg(actor);
        case "type": return qsTr("%1 · Typing").arg(actor);
        case "point": return qsTr("%1 · Pointing").arg(actor);
        case "click": return qsTr("%1 · Clicking").arg(actor);
        case "drag": return qsTr("%1 · Dragging").arg(actor);
        case "scroll": return qsTr("%1 · Scrolling").arg(actor);
        case "set":
        case "press": return qsTr("%1 · Working").arg(actor);
        }
        return actor;
    }

    component Actions: RowLayout {
        id: actions

        property bool expanded: false
        readonly property bool person: root.control.phase === "human" || root.control.phase === "live"
        spacing: 6

        KIcon { visible: actions.person; name: "person" }
        AgentMark {
            visible: !actions.person && !root.session.dosi
            program: root.session.program || ""
            session: root.session
            size: 18
        }
        DosiFace {
            visible: !actions.person && !!root.session.dosi
            size: 18
            mood: "resting"
            still: true
        }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 1
            PlainLabel {
                Layout.fillWidth: true
                text: [root.control.computer?.name, root.control.window || root.session.name].filter(Boolean).join(" · ")
                elide: Text.ElideMiddle
            }
            PlainLabel {
                Layout.fillWidth: true
                text: root.caption()
                color: KodosiTheme.inkMuted
                font.pixelSize: KodosiTheme.fontCaption
                elide: Text.ElideRight
            }
        }
        KButton {
            visible: root.watchable && !actions.expanded && root.control.phase !== "pausing"
            text: qsTr("Watch")
            compact: true
            onClicked: watch.open()
        }
        KButton {
            visible: root.control.canResume === true
            compact: true
            variant: KButton.Primary
            text: qsTr("Resume")
            onClicked: root.send("resume")
        }
        KIconButton {
            Accessible.name: qsTr("Stop control")
            glyph: "stop"
            destructive: true
            size: 26
            onClicked: root.send("stop")
        }
    }
    ColumnLayout {
        id: strip
        visible: root.presenting
        anchors.fill: parent
        anchors.leftMargin: 10
        anchors.rightMargin: 6
        spacing: 4
        Actions { Layout.fillWidth: true }
        PlainLabel {
            visible: !!root.control.watching?.length
            Layout.fillWidth: true
            text: (root.control.watching || []).join(", ")
            elide: Text.ElideRight
            color: KodosiTheme.inkMuted
            font.pixelSize: KodosiTheme.fontCaption
        }
        PlainLabel {
            visible: root.control.result === "obstructed"
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: qsTr("Bring the window to the front and close any open menus.")
            color: KodosiTheme.caution
        }
    }
    KDialog {
        id: watch
        width: parent ? Math.min(1120, parent.width - 32) : 800
        height: parent ? Math.min(820, parent.height - 32) : 600
        standardButtons: Dialog.Close
        contentItem: ColumnLayout {
            Actions { Layout.fillWidth: true; expanded: true }
            Loader {
                id: picture
                Layout.fillWidth: true
                Layout.fillHeight: true
                active: watch.visible && root.watchable
                sourceComponent: CanvasScreen {
                    sessionId: root.sessionId
                    computer: root.control.computer?.name || root.session.hostLabel || ""
                    shared: root.watchable
                    offline: !root.session.canControl
                    controlled: root.control
                    session: root.session
                }
            }
        }
    }
}
