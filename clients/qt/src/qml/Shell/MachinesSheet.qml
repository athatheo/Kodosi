pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

KPopover {
    id: root

    property string shown: ""
    readonly property var machines: Models.Devices.machines
    readonly property bool listed: machines.length > 1
    readonly property int index: Math.max(0, machines.findIndex(entry => entry.deviceId === shown))
    readonly property var machine: machines[index] || ({})
    readonly property var power: machine.power || ({})
    readonly property bool own: machine.own === true
    readonly property bool settles: machine.online === true && !power.busy
    readonly property bool canSleep: !own && settles && power.deviceId === machine.deviceId && !!power.deviceId
        && !power.away && !power.canWake && Models.Devices.localDeviceEnrolled
    readonly property string keepAwake: own ? Models.Devices.keepAwake : power.keepAwake || ""
    readonly property string wake: power.wakes || ""
    readonly property var launcher: own ? Models.Launcher : Models.Launcher.of(machine.deviceId || "")
    readonly property var allAgents: {
        if (machine.online !== true)
            return [];
        const list = launcher.agents || [];
        const tasks = launcher.tasks || ({});
        const active = list.filter(agent => agent.installed === true || (tasks[agent.agent] && tasks[agent.agent].status === "running"));
        const missing = list.filter(agent => agent.installed !== true && !(tasks[agent.agent] && tasks[agent.agent].status === "running"));
        return active.concat(missing);
    }
    readonly property var failedTasks: {
        const tasks = launcher.tasks || ({});
        return allAgents
            .map(agent => tasks[agent.agent])
            .filter(task => task && task.status === "failed" && task.message && task.message.length > 0);
    }
    readonly property var updatableAgents: machine.online === true ? (launcher.updatableAgents || []) : []
    readonly property string asked: opened && machine.online === true ? "asked " + (machine.deviceId || "") : ""
    property var watchedLauncher: null

    function syncWatch(): void {
        const next = opened && machine.online === true ? launcher : null;
        if (watchedLauncher && watchedLauncher !== next)
            watchedLauncher.watchTasks(false);
        watchedLauncher = next;
        if (next)
            next.watchTasks(true);
    }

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
        syncWatch();
        if (asked.length > 0) {
            launcher.refresh(false);
            launcher.checkUpdates(false);
        }
    }
    onClosed: syncWatch()
    Component.onDestruction: {
        if (watchedLauncher)
            watchedLauncher.watchTasks(false);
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
                text: qsTr("Machines")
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
                Accessible.name: qsTr("Machines")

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
                                    iconName: Models.Devices.computerIcons[row.modelData.deviceId] || "machines"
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
                                    name: row.power.away === "asleep" ? "asleep" : "offline"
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
            Flickable {
                Layout.alignment: Qt.AlignTop
                Layout.fillWidth: true
                Layout.preferredHeight: root.parent ? Math.max(360, Math.min(580, root.parent.height - 140)) : 520
                contentWidth: width
                contentHeight: detail.implicitHeight
                clip: true
                boundsBehavior: Flickable.StopAtBounds
                ScrollBar.vertical: KScrollBar { policy: KScrollBar.AsNeeded }

                ColumnLayout {
                    id: detail

                    width: parent.width
                    spacing: 18

                    RowLayout {
                        Layout.fillWidth: true
                        Layout.leftMargin: 22
                        Layout.rightMargin: 22
                        spacing: 14

                        IconTile {
                            iconName: Models.Devices.computerIcons[root.machine.deviceId || ""] || "machines"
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
                            visible: root.canSleep

                            onClicked: sleep.ask()
                        }
                    }
                    PlainLabel {
                        Layout.fillWidth: true
                        Layout.leftMargin: 22
                        Layout.rightMargin: 22
                        visible: text.length > 0
                        text: root.power.problem || ""
                        wrapMode: Text.WordWrap
                        padding: 10
                        leftPadding: 12
                        background: Raised {
                            radius: KodosiTheme.radiusMd
                        }
                    }
                    ListGroup {
                        Layout.fillWidth: true
                        Layout.leftMargin: 22
                        Layout.rightMargin: 22
                        visible: root.keepAwake.length > 0 || root.wake.length > 0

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
                                visible: root.canSleep && root.power.canTest === true

                                onClicked: testWake.ask()
                            }
                        }
                    }
                    ColumnLayout {
                        Layout.fillWidth: true
                        Layout.leftMargin: 22
                        Layout.rightMargin: 22
                        spacing: 8
                        visible: root.allAgents.length > 0

                        RowLayout {
                            Layout.fillWidth: true
                            Layout.minimumHeight: 28
                            spacing: 8

                            PlainLabel {
                                Layout.fillWidth: true
                                Layout.leftMargin: 4
                                text: qsTr("Agents")
                                color: KodosiTheme.inkFaint
                                font.pixelSize: KodosiTheme.fontCaption
                                font.weight: Font.Medium
                            }
                            BreathingDot {
                                visible: root.launcher.checkingUpdates === true
                                color: KodosiTheme.glowOrange
                            }
                            PlainLabel {
                                visible: root.launcher.checkingUpdates === true
                                text: qsTr("Checking…")
                                color: KodosiTheme.inkMuted
                                font.pixelSize: KodosiTheme.fontFootnote
                                objectName: "machines.agents.checking"
                            }
                            KButton {
                                Accessible.id: objectName
                                objectName: "machines.agents.checkUpdates"
                                compact: true
                                variant: KButton.Ghost
                                text: qsTr("Check for updates")
                                visible: root.launcher.checkingUpdates !== true

                                onClicked: root.launcher.checkUpdates(true)
                            }
                            KButton {
                                Accessible.id: objectName
                                objectName: "machines.agents.updateAll"
                                compact: true
                                variant: KButton.Primary
                                text: qsTr("Update all")
                                visible: root.updatableAgents.length > 1

                                onClicked: root.launcher.updateAllAgents()
                            }
                        }
                        ListGroup {
                            Layout.fillWidth: true

                            Repeater {
                                model: root.allAgents

                                delegate: ListRow {
                                    id: agentRow

                                    required property var modelData
                                    readonly property string agentId: modelData.agent || ""
                                    readonly property bool installed: modelData.installed === true
                                    readonly property var updateInfo: (root.launcher.updates || ({}))[agentId] || ({})
                                    readonly property var taskInfo: (root.launcher.tasks || ({}))[agentId] || ({})
                                    readonly property bool running: taskInfo.status === "running"
                                    readonly property bool hasUpdate: installed && updateInfo.updateAvailable === true && updateInfo.canUpdate === true
                                    readonly property bool upToDate: installed && updateInfo.updateAvailable !== true && root.launcher.updatesChecked === true && !!(updateInfo.installedVersion || "") && !!(updateInfo.latestVersion || "")

                                    objectName: "machines.agent." + agentId
                                    minimumHeight: 56
                                    title: Models.DesktopSettings.agentLabel(agentId)
                                    titleColor: (installed || running) ? KodosiTheme.ink : KodosiTheme.inkMuted
                                    monoSubtitle: installed && subtitle.length > 0
                                    subtitle: {
                                        const cur = updateInfo.installedVersion || "";
                                        const lat = updateInfo.latestVersion || "";
                                        if (running) {
                                            if (taskInfo.kind === "update")
                                                return (cur && lat && cur !== lat) ? (cur + " → " + lat) : cur;
                                            return "";
                                        }
                                        if (installed) {
                                            if (updateInfo.updateAvailable === true && cur && lat)
                                                return cur + " → " + lat;
                                            return cur;
                                        }
                                        return qsTr("Not installed");
                                    }

                                    leading: AgentMark {
                                        program: agentRow.agentId
                                        size: 28
                                        asleep: !agentRow.installed && !agentRow.running
                                        working: agentRow.running
                                    }
                                    BreathingDot {
                                        visible: agentRow.running
                                        color: KodosiTheme.glowOrange
                                    }
                                    PlainLabel {
                                        visible: agentRow.running
                                        text: agentRow.taskInfo.kind === "install" ? qsTr("Installing…") : qsTr("Updating…")
                                        color: KodosiTheme.inkMuted
                                        font.pixelSize: KodosiTheme.fontFootnote
                                        objectName: "machines.agent." + agentRow.agentId + ".busy"
                                    }
                                    StatusSign {
                                        visible: !agentRow.running && agentRow.upToDate
                                        session: ({ sign: "done", asks: true, signLabel: qsTr("Up to date") })
                                    }
                                    KButton {
                                        Accessible.id: objectName
                                        objectName: "machines.agent." + agentRow.agentId + ".update"
                                        compact: true
                                        variant: KButton.Secondary
                                        text: qsTr("Update")
                                        visible: !agentRow.running && agentRow.installed && (agentRow.hasUpdate || (root.launcher.updatesChecked === true && !agentRow.upToDate && agentRow.updateInfo.canUpdate === true))

                                        onClicked: root.launcher.updateAgent(agentRow.agentId)
                                    }
                                    KButton {
                                        Accessible.id: objectName
                                        objectName: "machines.agent." + agentRow.agentId + ".install"
                                        compact: true
                                        variant: KButton.Secondary
                                        text: qsTr("Install")
                                        visible: !agentRow.running && !agentRow.installed

                                        onClicked: root.launcher.installAgent(agentRow.agentId)
                                    }
                                }
                            }
                        }
                        Repeater {
                            model: root.failedTasks

                            delegate: RowLayout {
                                id: failedRow

                                required property var modelData
                                Layout.fillWidth: true
                                spacing: 10

                                PlainLabel {
                                    Layout.fillWidth: true
                                    text: failedRow.modelData.message || ""
                                    wrapMode: Text.WordWrap
                                    padding: 10
                                    leftPadding: 12
                                    font.pixelSize: KodosiTheme.fontFootnote
                                    background: Raised {
                                        radius: KodosiTheme.radiusMd
                                    }
                                }
                                KButton {
                                    readonly property string command: failedRow.modelData.command || ""

                                    Accessible.id: objectName
                                    objectName: "machines.agent." + (failedRow.modelData.agent || "") + ".retry"
                                    compact: true
                                    variant: KButton.Secondary
                                    text: command.length > 0 ? qsTr("Run in a session") : qsTr("Try again")

                                    onClicked: {
                                        if (command.length > 0) {
                                            if (Models.SessionActions.create("", "", command, "", "", ({}), root.own ? "" : root.machine.deviceId))
                                                root.close();
                                        } else if (failedRow.modelData.kind === "install") {
                                            root.launcher.installAgent(failedRow.modelData.agent);
                                        } else {
                                            root.launcher.updateAgent(failedRow.modelData.agent);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    component MachineQuestion: KDialog {
        property string deviceId: ""
        property string label: ""

        property string warning: ""
        property bool checking: false
        readonly property bool valid: root.opened && root.canSleep && root.machine.deviceId === deviceId
            && (root.power.sleepWarning || "") === warning && (!checking || root.power.canTest === true)

        function ask(): void {
            deviceId = root.machine.deviceId;
            label = root.machine.label || "";
            warning = root.power.sleepWarning || "";
            if (valid)
                open();
        }

        onValidChanged: {
            if (!valid && visible)
                reject();
        }

        standardButtons: Dialog.Ok | Dialog.Cancel
    }
    MachineQuestion {
        id: sleep

        title: qsTr("Put %1 to sleep?").arg(label)
        onOpened: standardButton(Dialog.Ok).text = qsTr("Sleep")

        onAccepted: if (valid) Models.Devices.sleep(deviceId)

        PlainLabel {
            width: 340
            color: KodosiTheme.inkMuted
            text: [qsTr("Its sessions pause until it wakes."), sleep.warning].filter(part => part.length > 0).join("\n\n")
            wrapMode: Text.WordWrap
        }
    }
    MachineQuestion {
        id: testWake
        checking: true

        title: qsTr("Check that %1 wakes from sleep?").arg(label)
        onOpened: standardButton(Dialog.Ok).text = qsTr("Check")

        onAccepted: if (valid) Models.Devices.testWake(deviceId)

        PlainLabel {
            width: 340
            color: KodosiTheme.inkMuted
            text: qsTr("Kodosi puts it to sleep, then wakes it.")
            wrapMode: Text.WordWrap
        }
    }
}
