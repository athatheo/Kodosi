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
    // The state of the wake when there is something to show for it: a result, or a test to start.
    readonly property string wake: power.wakes === "untested" && power.canTest !== true ? "" : power.wakes || ""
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
            Layout.minimumHeight: root.listed ? 210 : 0
            spacing: 0

            Well {
                id: list

                Layout.alignment: Qt.AlignTop
                Layout.leftMargin: 14
                Layout.preferredWidth: 228
                implicitHeight: rows.implicitHeight + 12
                visible: root.listed
                radius: KodosiTheme.radiusXl
                Accessible.role: Accessible.List
                Accessible.name: qsTr("My machines")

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

                            function go(step: int): void {
                                const next = root.machines[row.index + step];
                                if (!next)
                                    return;
                                root.shown = next.deviceId;
                                items.itemAt(row.index + step).forceActiveFocus(Qt.TabFocusReason);
                            }

                            Accessible.id: objectName
                            Accessible.role: Accessible.ListItem
                            Accessible.name: modelData.label
                            Accessible.description: modelData.own === true ? "" : modelData.kind || ""
                            Accessible.selected: selected
                            Accessible.onPressAction: row.clicked()
                            objectName: "panel.machines.machine." + modelData.deviceId
                            width: rows.width
                            height: 44
                            padding: 0
                            hoverEnabled: true
                            Keys.onUpPressed: row.go(-1)
                            Keys.onDownPressed: row.go(1)

                            contentItem: RowLayout {
                                spacing: 10

                                IconTile {
                                    Layout.leftMargin: 10
                                    iconName: "laptop"
                                    tint: row.modelData.own === true ? KodosiTheme.accent : KodosiTheme.tileTeal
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

                            KFocusIndicator { active: row.visualFocus }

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
                        tint: root.own ? KodosiTheme.accent : KodosiTheme.tileTeal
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
                        text: root.power.busy === "testing" ? qsTr("Checking…") : qsTr("Waking…")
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

                        onClicked: sleep.ask(root.machine)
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
                    visible: root.keepAwake.length > 0 || root.wake.length > 0 || root.agents.length > 0

                    ListRow {
                        visible: root.keepAwake.length > 0
                        iconName: "sun"
                        tint: KodosiTheme.tileOrange
                        title: qsTr("Stay awake")
                        subtitle: root.keepAwake === "always" ? qsTr("On battery, only while agents work.") : ""
                        wholeSubtitle: true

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
                    ListRow {
                        visible: root.wake.length > 0
                        iconName: "alarm"
                        tint: KodosiTheme.tileTeal
                        title: qsTr("Wake from sleep")
                        subtitle: root.wake === "blocked" ? root.power.note || "" : ""
                        wholeSubtitle: true
                        objectName: "panel.machines.wakes"

                        StatusSign {
                            session: root.wake === "tested" ? ({ sign: "done", asks: true, signLabel: qsTr("Done") })
                                : root.wake === "blocked" ? ({ sign: "failed", asks: true, signLabel: qsTr("Failed") }) : null
                        }
                        KButton {
                            Accessible.id: objectName
                            compact: true
                            objectName: "panel.machines.testWake"
                            text: qsTr("Check…")
                            visible: root.power.canTest === true

                            onClicked: testWake.ask(root.machine)
                        }
                    }
                    ListRow {
                        visible: root.agents.length > 0
                        iconName: "agents"
                        tint: KodosiTheme.tileBlue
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
    // A question about one computer keeps that computer, as the list can lose it while the question
    // is open and the sheet then shows this computer.
    component MachineQuestion: KDialog {
        property string deviceId: ""
        property string label: ""

        function ask(machine: var): void {
            deviceId = machine.deviceId;
            label = machine.label || "";
            open();
        }

        standardButtons: Dialog.Ok | Dialog.Cancel
    }
    MachineQuestion {
        id: sleep

        readonly property var power: root.machines.find(entry => entry.deviceId === sleep.deviceId)?.power ?? ({})

        title: qsTr("Put %1 to sleep?").arg(label)
        onOpened: standardButton(Dialog.Ok).text = qsTr("Sleep")

        onAccepted: Models.Devices.sleep(deviceId)

        PlainLabel {
            width: 340
            color: KodosiTheme.inkMuted
            text: [qsTr("Its sessions pause until it wakes."), sleep.power.sleepWarning || ""].filter(part => part.length > 0).join("\n\n")
            wrapMode: Text.WordWrap
        }
    }
    MachineQuestion {
        id: testWake

        title: qsTr("Check that %1 wakes from sleep?").arg(label)
        onOpened: standardButton(Dialog.Ok).text = qsTr("Check")

        onAccepted: Models.Devices.testWake(deviceId)

        PlainLabel {
            width: 340
            color: KodosiTheme.inkMuted
            text: qsTr("Kodosi puts it to sleep, then wakes it.")
            wrapMode: Text.WordWrap
        }
    }
}
