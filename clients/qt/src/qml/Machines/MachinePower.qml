import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// When a computer stays awake, and whether Kodosi can wake it.
ListGroup {
    id: root

    required property var machine
    readonly property bool own: machine.here === true
    readonly property bool canSleep: machine.canSleep === true
    readonly property string keepAwake: machine.keepAwake || ""
    readonly property string wake: machine.wakes || ""

    signal testAsked()

    visible: keepAwake.length > 0 || wake.length > 0

    ListRow {
        visible: root.keepAwake.length > 0
        iconName: "awake"
        tint: KodosiTheme.tileOrange
        title: qsTr("Stay awake")
        subtitle: root.keepAwake === "always" ? qsTr("On battery, only while agents work.") : ""
        wholeSubtitle: true

        SegmentedPill {
            compact: true
            enabled: root.own || root.canSleep
            options: [
                { value: "agents", label: qsTr("While agents work") },
                { value: "always", label: qsTr("Always") },
                { value: "never", label: qsTr("Off") }
            ]
            currentValue: root.keepAwake
            onActivated: value => {
                if (root.own)
                    Models.Devices.setKeepAwake(value);
                else
                    Models.Devices.setKeepAwake(value, root.machine.deviceId);
            }
        }
    }
    ListRow {
        visible: root.wake.length > 0
        iconName: "alarm"
        tint: KodosiTheme.tileTeal
        title: qsTr("Wake from sleep")
        subtitle: root.wake === "blocked" ? root.machine.note || "" : ""
        wholeSubtitle: true

        StatusSign {
            session: root.wake === "tested" ? Models.Sessions.signNamed("done")
                : root.wake === "blocked" ? Models.Sessions.signNamed("failed") : null
        }
        KButton {
            compact: true
            text: qsTr("Check…")
            visible: root.canSleep && root.machine.canTest === true

            onClicked: root.testAsked()
        }
    }
}
