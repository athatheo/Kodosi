pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

KPopover {
    id: root

    // The computer that the sheet shows. An empty id is this computer.
    property string shown: ""
    readonly property var machines: Models.Devices.machines
    readonly property bool listed: machines.length > 1
    readonly property int index: Math.max(0, machines.findIndex(entry => entry.deviceId === shown))
    readonly property var machine: machines[index] || ({})
    readonly property var power: machine.power || ({})
    readonly property bool own: machine.own === true
    readonly property bool settles: machine.online === true && !power.busy
    readonly property string keepAwake: own ? Models.Devices.keepAwake : power.keepAwake || ""
    readonly property var launcher: own ? Models.Launcher : Models.Launcher.of(machine.deviceId || "")
    readonly property var agents: machine.online === true ? launcher.agents.filter(agent => agent.installed === true) : []
    readonly property string asked: opened && machine.online === true ? "asked " + (machine.deviceId || "") : ""

    function openAt(computer: string): void {
        shown = computer;
        open();
    }

    focus: true
    modal: true
    objectName: "panel.machines"
    padding: 0
    parent: Overlay.overlay
    radius: KodosiTheme.radiusSheet
    elevation: 3
    width: Math.min(listed ? 760 : 520, parent ? parent.width - 32 : 760)
    x: parent ? (parent.width - width) / 2 : 0
    y: parent ? (parent.height - height) / 2 : 0

    onAskedChanged: {
        if (asked.length > 0)
            launcher.refresh(false);
    }

    contentItem: ColumnLayout {
        spacing: 0

        RowLayout {
            Layout.fillWidth: true
            Layout.preferredHeight: 60
            Layout.leftMargin: 22
            Layout.rightMargin: 14
            spacing: 10

            PlainLabel {
                Layout.fillWidth: true
                font.pixelSize: KodosiTheme.fontTitle
                font.weight: Font.DemiBold
                text: qsTr("My machines")
            }
            KIconButton {
                Accessible.id: objectName
                Accessible.name: qsTr("Close")
                glyph: "close"
                objectName: "panel.machines.close"

                onClicked: root.close()
            }
        }
        RowLayout {
            Layout.fillWidth: true
            Layout.bottomMargin: 22
            // The pages of the computers differ in height; the sheet keeps one height for most of them.
            Layout.minimumHeight: root.listed ? 300 : 0
            spacing: 0

            Well {
                id: list

                Layout.alignment: Qt.AlignTop
                Layout.leftMargin: 14
                Layout.preferredWidth: 228
                implicitHeight: rows.implicitHeight + 12
                visible: root.listed
                radius: KodosiTheme.radiusXl

                SelectionPill {
                    readonly property Item row: items.count > root.index ? items.itemAt(root.index) : null

                    x: 6
                    y: row ? rows.y + row.y : 6
                    width: rows.width
                    height: 44
                    radius: KodosiTheme.radiusLg
                    visible: row !== null

                    Behavior on y { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
                }
                Column {
                    id: rows

                    x: 6
                    y: 6
                    width: list.width - 12
                    spacing: 2

                    Repeater {
                        id: items

                        model: root.machines

                        delegate: AbstractButton {
                            id: row

                            required property var modelData
                            required property int index
                            readonly property bool selected: index === root.index
                            readonly property var power: modelData.power || ({})

                            Accessible.id: objectName
                            Accessible.name: modelData.label
                            Accessible.description: modelData.own === true ? "" : modelData.kind || ""
                            Accessible.selected: selected
                            objectName: "panel.machines.machine." + modelData.deviceId
                            width: rows.width
                            height: 44
                            padding: 0
                            hoverEnabled: true

                            contentItem: RowLayout {
                                spacing: 10

                                IconTile {
                                    Layout.leftMargin: 10
                                    iconName: "laptop"
                                    tint: row.modelData.own === true ? KodosiTheme.accent : "#4f9bb0"
                                    size: 26
                                }
                                PlainLabel {
                                    Layout.fillWidth: true
                                    text: row.modelData.label
                                    color: row.modelData.online === true ? KodosiTheme.ink : KodosiTheme.inkMuted
                                    font.weight: Font.Medium
                                    elide: Text.ElideRight
                                }
                                BreathingDot {
                                    Layout.rightMargin: 12
                                    visible: row.power.busy === "waking"
                                    color: KodosiTheme.glowOrange
                                }
                                KIcon {
                                    Layout.rightMargin: 12
                                    Layout.preferredWidth: KodosiTheme.scaled(12)
                                    Layout.preferredHeight: KodosiTheme.scaled(12)
                                    visible: row.modelData.online !== true && row.power.busy !== "waking"
                                    name: row.modelData.asleep === true ? "moon" : "offline"
                                    color: KodosiTheme.inkFaint
                                }
                            }
                            background: Rectangle {
                                radius: KodosiTheme.radiusLg
                                color: KodosiTheme.alpha(KodosiTheme.ink, !row.selected && row.hovered ? 0.06 : 0)
                            }

                            onClicked: root.shown = modelData.deviceId
                        }
                    }
                }
            }
            ColumnLayout {
                Layout.alignment: Qt.AlignTop
                Layout.fillWidth: true
                Layout.leftMargin: 22
                Layout.rightMargin: 22
                spacing: 18

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 14

                    IconTile {
                        iconName: "laptop"
                        tint: root.own ? KodosiTheme.accent : "#4f9bb0"
                        size: 44
                    }
                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2

                        PlainLabel {
                            Layout.fillWidth: true
                            text: root.machine.label || ""
                            font.pixelSize: KodosiTheme.fontTitle
                            font.weight: Font.DemiBold
                            elide: Text.ElideRight
                        }
                        PlainLabel {
                            Layout.fillWidth: true
                            visible: text.length > 0
                            text: root.machine.kind || ""
                            color: KodosiTheme.inkMuted
                            font.pixelSize: KodosiTheme.fontFootnote
                        }
                    }
                    BreathingDot {
                        visible: !!root.power.busy
                        color: KodosiTheme.glowOrange
                    }
                    PlainLabel {
                        visible: !!root.power.busy
                        text: root.power.busy === "testing" ? qsTr("Testing…") : qsTr("Waking…")
                        color: KodosiTheme.inkMuted
                        font.pixelSize: KodosiTheme.fontFootnote
                        objectName: "panel.machines.busy"
                    }
                    KButton {
                        Accessible.id: objectName
                        objectName: "panel.machines.wake"
                        text: qsTr("Wake")
                        variant: KButton.Primary
                        visible: !root.power.busy && root.power.canWake === true && Models.Devices.localDeviceEnrolled

                        onClicked: Models.Devices.wake(root.machine.deviceId)
                    }
                    KButton {
                        Accessible.id: objectName
                        objectName: "panel.machines.sleep"
                        text: qsTr("Sleep…")
                        visible: !root.own && root.settles && !!root.power.deviceId && Models.Devices.localDeviceEnrolled

                        onClicked: sleep.open()
                    }
                }
                PlainLabel {
                    Layout.fillWidth: true
                    visible: text.length > 0
                    text: root.power.problem || ""
                    wrapMode: Text.WordWrap
                    padding: 10
                    leftPadding: 12
                    background: Rectangle {
                        color: KodosiTheme.cautionSoft
                        radius: KodosiTheme.radiusMd
                    }
                }
                ListGroup {
                    Layout.fillWidth: true
                    visible: root.keepAwake.length > 0
                    footer: !root.settles ? qsTr("You can change this while it is online.")
                        : root.own ? (root.keepAwake === "always"
                            ? qsTr("This computer does not go to sleep by itself while Kodosi runs. On battery, it stays awake only while agents work.")
                            : root.keepAwake === "never"
                            ? qsTr("This computer can go to sleep while an agent works. The agent then pauses until the computer wakes.")
                            : qsTr("This computer does not go to sleep by itself while an agent works, or for a few minutes after. An agent that waits for you does not keep it awake."))
                        : (root.keepAwake === "always"
                            ? qsTr("%1 does not go to sleep by itself while Kodosi runs. On battery, it stays awake only while agents work.")
                            : root.keepAwake === "never"
                            ? qsTr("%1 can go to sleep while an agent works. The agent then pauses until it wakes.")
                            : qsTr("%1 does not go to sleep by itself while an agent works, or for a few minutes after. An agent that waits for you does not keep it awake.")).arg(root.machine.label || "")

                    ListRow {
                        iconName: "sun"
                        tint: "#d98a5f"
                        title: qsTr("Stay awake")

                        SegmentedPill {
                            compact: true
                            enabled: root.settles
                            identifier: "panel.machines.keepAwake"
                            options: [
                                { value: "agents", label: qsTr("While agents work") },
                                { value: "always", label: qsTr("Always") },
                                { value: "never", label: qsTr("Never") }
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
                }
                ListGroup {
                    Layout.fillWidth: true
                    visible: (root.power.note || "").length > 0 || root.agents.length > 0

                    ListRow {
                        visible: title.length > 0
                        iconName: "alarm"
                        tint: "#4f9bb0"
                        title: root.power.note || ""
                        wholeTitle: true

                        StatusSign {
                            session: root.power.wakes === "tested" ? ({ sign: "done", asks: true })
                                : root.power.wakes === "blocked" ? ({ sign: "failed", asks: true }) : null
                        }
                        KButton {
                            Accessible.id: objectName
                            compact: true
                            objectName: "panel.machines.testWake"
                            text: qsTr("Test wake…")
                            visible: root.power.canTest === true

                            onClicked: testWake.open()
                        }
                    }
                    ListRow {
                        visible: root.agents.length > 0
                        iconName: "sparkle"
                        tint: "#5b82c9"
                        title: qsTr("Agents")

                        Repeater {
                            model: root.agents

                            delegate: AgentMark {
                                id: mark

                                required property var modelData

                                program: modelData.agent
                                size: 24
                                Accessible.name: Models.DesktopSettings.agentLabel(modelData.agent)

                                HoverHandler { id: pointer }
                                ToolTip.text: Models.DesktopSettings.agentLabel(mark.modelData.agent)
                                ToolTip.visible: pointer.hovered
                                ToolTip.delay: Tip.delay
                            }
                        }
                    }
                }
            }
        }
    }
    KDialog {
        id: sleep

        standardButtons: Dialog.Ok | Dialog.Cancel
        title: qsTr("Put %1 to sleep?").arg(root.machine.label || "")
        onOpened: standardButton(Dialog.Ok).text = qsTr("Sleep")

        onAccepted: Models.Devices.sleep(root.machine.deviceId)

        PlainLabel {
            width: 340
            color: KodosiTheme.inkMuted
            text: [qsTr("Its terminals pause until it wakes."), root.power.sleepWarning || ""].filter(part => part.length > 0).join("\n\n")
            wrapMode: Text.WordWrap
        }
    }
    KDialog {
        id: testWake

        standardButtons: Dialog.Ok | Dialog.Cancel
        title: qsTr("Test the wake of %1?").arg(root.machine.label || "")
        onOpened: standardButton(Dialog.Ok).text = qsTr("Test")

        onAccepted: Models.Devices.testWake(root.machine.deviceId)

        PlainLabel {
            width: 340
            color: KodosiTheme.inkMuted
            text: qsTr("Kodosi puts it to sleep and wakes it again. Its terminals pause for about a minute. If it does not wake, wake it by hand.")
            wrapMode: Text.WordWrap
        }
    }
}
