pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

ColumnLayout {
    id: root

    readonly property var details: Models.Dosi.details
    readonly property var choice: details.setup || ({})
    readonly property var installed: details.agents || []
    readonly property string agent: choice.agent || installed[0] || ""
    readonly property var setup: (choice.picks || []).find(entry => entry.agent === agent) || ({})
    readonly property var info: Models.Launcher.agents.find(entry => entry.agent === agent) || null
    readonly property var modelSet: agent.length > 0 ? Models.Launcher.models[agent] : undefined
    readonly property var efforts: effortsFor(setup.model)
    readonly property var instructions: Models.Dosi.instructions
    readonly property var memoryDoc: Models.Dosi.memory
    property string draft: ""
    property bool editing: false
    property string memoryDraft: ""
    property bool editingMemory: false
    property bool saved: false
    readonly property bool changed: instructions.loaded === true && draft !== instructions.text
    readonly property bool memoryChanged: memoryDoc.loaded === true && memoryDraft !== memoryDoc.text
    readonly property int maxMemoryLines: 200
    readonly property int maxMemoryBytes: 12 * 1024
    readonly property int maxMemoryKB: 12
    readonly property int memoryLines: Models.Dosi.memoryLineCount(memoryDraft)
    readonly property int memoryBytes: Models.Dosi.memoryByteCount(memoryDraft)
    readonly property bool memoryOverLimit: memoryLines > maxMemoryLines || memoryBytes > maxMemoryBytes

    function effortsFor(id: var): var {
        return modelSet ? Models.Launcher.efforts(modelSet, id || "") : []
    }
    function chooseModel(id: string): void {
        const kept = effortsFor(id).some(entry => entry.id === setup.effort)
        choose({ model: id, effort: (kept || !modelSet) ? setup.effort || "" : "" })
    }

    function choose(next: var): void {
        Models.Dosi.choose(Object.assign({ type: "pick", agent: agent, account: setup.account || "", model: setup.model || "", effort: setup.effort || "" }, next))
    }

    spacing: 22
    onVisibleChanged: {
        if (!visible)
            return
        Models.Launcher.refresh()
        Models.Dosi.loadInstructions()
        Models.Dosi.loadMemory()
        if (agent.length > 0)
            Models.Launcher.loadModels(agent)
    }
    onAgentChanged: {
        if (visible && agent.length > 0)
            Models.Launcher.loadModels(agent)
    }

    Connections {
        function onInstructionsChanged() {
            if (!root.changed || (Models.Dosi.instructions.saving === false && !Models.Dosi.instructions.failed && !(Models.Dosi.instructions.message || "").length))
                root.draft = Models.Dosi.instructions.text || ""
        }
        function onMemoryChanged() {
            if (!root.memoryChanged || (Models.Dosi.memory.saving === false && !Models.Dosi.memory.failed && !(Models.Dosi.memory.message || "").length))
                root.memoryDraft = Models.Dosi.memory.text || ""
        }
        function onSaved() {
            root.saved = true
            savedLife.restart()
        }

        target: Models.Dosi
    }
    Timer {
        id: savedLife
        interval: 2000
        onTriggered: root.saved = false
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: 14

        DosiFace {
            size: 52
            mood: Models.DesktopState.dosiOn ? Models.Dosi.mood : "off"
        }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 4

            PlainLabel {
                text: "Dosi"
                font.pixelSize: KodosiTheme.fontTitle
                font.weight: Font.DemiBold
            }
            PlainLabel {
                Layout.fillWidth: true
                text: qsTr("Your personal assistant in Kodosi")
                color: KodosiTheme.inkMuted
                font.pixelSize: KodosiTheme.fontFootnote
            }
        }
        SegmentedPill {
            visible: Models.DesktopState.dosiOn && root.installed.length > 1
            compact: true
            identifier: "settings.dosi.agent"
            options: root.installed.map(entry => ({ value: entry, label: Models.DesktopSettings.agentLabel(entry) }))
            currentValue: root.agent
            onActivated: value => Models.Dosi.choose({ type: "tab", agent: value })
        }
    }
    ListGroup {
        Layout.fillWidth: true

        ListRow {
            iconName: "dosi"
            tint: KodosiTheme.tileOrange
            title: qsTr("Use Dosi")
            subtitle: qsTr("On this computer")

            KSwitch {
                Accessible.id: objectName
                Accessible.name: qsTr("Use Dosi")
                checked: Models.DesktopState.dosiOn
                objectName: "settings.dosi.on"

                onToggled: {
                    const wanted = checked;
                    checked = Qt.binding(() => Models.DesktopState.dosiOn);
                    Models.Dosi.use(wanted);
                }
            }
        }
    }
    ColumnLayout {
        Layout.fillWidth: true
        visible: Models.DesktopState.dosiOn && root.agent.length > 0
        spacing: 8

        ListGroup {
            Layout.fillWidth: true

            ListRow {
                title: Models.DesktopSettings.agentLabel(root.agent)
                subtitle: qsTr("Account")
                leading: AgentMark { program: root.agent; size: 28 }

                KPicker {
                    objectName: "settings.dosi.account"
                    values: [{ value: "", label: qsTr("Default") }].concat((root.info ? root.info.accounts : [])
                        .filter(entry => entry.name !== "default")
                        .map(entry => ({ value: entry.name, label: entry.identity || entry.name })))
                    current: root.setup.account || ""
                    onPicked: value => root.choose({ account: value })
                }
            }
            ListRow {
                title: qsTr("Model")
                iconName: "agent"
                tint: KodosiTheme.tilePurple

                KPicker {
                    objectName: "settings.dosi.model"
                    values: [{ value: "", label: qsTr("The agent's choice") }].concat((root.modelSet ? root.modelSet.models : [])
                        .map(entry => ({ value: entry.id, label: entry.label })))
                    current: root.setup.model || ""
                    onPicked: value => root.chooseModel(value)
                }
            }
            ListRow {
                visible: root.efforts.length > 0
                title: qsTr("Effort")
                iconName: "gauge"
                tint: KodosiTheme.tileTeal

                KPicker {
                    objectName: "settings.dosi.effort"
                    values: [{ value: "", label: qsTr("The agent's choice") }].concat(root.efforts
                        .map(entry => ({ value: entry.id, label: Models.DesktopSettings.effortLabel(entry.id) })))
                    current: root.setup.effort || ""
                    onPicked: value => root.choose({ effort: value })
                }
            }
        }
        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 4
            Layout.rightMargin: 4
            spacing: 6

            PlainLabel {
                Layout.fillWidth: true
                text: qsTr("Dosi uses these from your next message.")
                color: KodosiTheme.inkFaint
                font.pixelSize: KodosiTheme.fontCaption
                wrapMode: Text.WordWrap
            }
            Row {
                spacing: 4
                opacity: root.saved ? 1 : 0
                scale: root.saved ? 1 : 0.9
                objectName: "settings.dosi.saved"

                Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade; easing.type: Easing.OutCubic } }
                Behavior on scale { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }

                KIcon {
                    anchors.verticalCenter: parent.verticalCenter
                    width: KodosiTheme.scaled(11)
                    height: KodosiTheme.scaled(11)
                    name: "check"
                    color: KodosiTheme.ready
                }
                PlainLabel {
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTr("Saved")
                    color: KodosiTheme.ready
                    font.pixelSize: KodosiTheme.fontCaption
                }
            }
        }
    }
    ListGroup {
        Layout.fillWidth: true
        visible: Models.DesktopState.dosiOn && root.agent.length === 0
        footer: qsTr("Dosi runs on Claude Code or Codex. Install one, then come back.")

        Repeater {
            model: Models.Launcher.agents.filter(entry => entry.agent === "claude" || entry.agent === "codex")

            ListRow {
                id: offer

                required property var modelData

                title: Models.DesktopSettings.agentLabel(modelData.agent)
                subtitle: modelData.install || ""
                leading: AgentMark { program: offer.modelData.agent; size: 28; asleep: true }

                KButton {
                    compact: true
                    text: qsTr("Copy")
                    onClicked: Models.DesktopFiles.copyText(offer.modelData.install)
                }
            }
        }
    }
    ListGroup {
        Layout.fillWidth: true
        visible: Models.DesktopState.dosiOn
        footer: root.editing ? qsTr("Saved in SOUL.md and synced across your computers.") : ""

        ListRow {
            title: qsTr("Instructions")
            subtitle: root.instructions.edited === true ? qsTr("Yours") : qsTr("Standard")
            iconName: "agent"
            tint: KodosiTheme.tileTeal

            RowLayout {
                spacing: 6

                KButton {
                    visible: root.editing && root.instructions.edited === true
                    compact: true
                    variant: KButton.Ghost
                    text: qsTr("Use the standard ones")
                    enabled: root.instructions.saving !== true
                    objectName: "settings.dosi.instructions.reset"
                    Accessible.id: objectName
                    onClicked: Models.Dosi.resetInstructions()
                }
                KButton {
                    visible: root.editing && root.changed
                    compact: true
                    variant: KButton.Primary
                    text: qsTr("Save")
                    enabled: root.instructions.saving !== true
                    objectName: "settings.dosi.instructions.save"
                    Accessible.id: objectName
                    onClicked: Models.Dosi.saveInstructions(root.draft)
                }
                KButton {
                    visible: !(root.editing && root.changed)
                    compact: true
                    text: root.editing ? qsTr("Done") : qsTr("Edit")
                    enabled: root.instructions.loaded === true
                    objectName: "settings.dosi.instructions.edit"
                    Accessible.id: objectName
                    onClicked: {
                        root.editing = !root.editing
                        if (root.editing)
                            Models.Dosi.loadInstructions()
                    }
                }
            }
        }
    }
    Item {
        Layout.fillWidth: true
        Layout.preferredHeight: Math.min(420, Math.max(240, editor.contentHeight + 22))
        visible: Models.DesktopState.dosiOn && root.editing
        opacity: unfold.progress
        transform: Arrive { id: unfold; rise: 6 }
        onVisibleChanged: {
            if (visible)
                unfold.play()
        }

        Well {
            anchors.fill: parent
            radius: KodosiTheme.radiusLg
        }
        ScrollView {
            id: editor
            anchors.fill: parent
            anchors.margins: 10

            TextArea {
                text: root.draft
                enabled: root.instructions.loaded === true
                color: KodosiTheme.ink
                selectionColor: KodosiTheme.accent
                selectedTextColor: KodosiTheme.accentInk
                font.family: "monospace"
                font.pixelSize: KodosiTheme.fontFootnote
                wrapMode: TextEdit.Wrap
                background: null
                objectName: "settings.dosi.instructions"
                Accessible.id: objectName
                Accessible.name: qsTr("Instructions")
                onTextChanged: root.draft = text
            }
        }
    }
    ListGroup {
        Layout.fillWidth: true
        visible: Models.DesktopState.dosiOn
        footer: root.editingMemory ? qsTr("Saved in MEMORY.md and synced across your computers.") : ""

        ListRow {
            title: qsTr("Memory")
            subtitle: root.memoryDoc.edited === true ? qsTr("Yours") : qsTr("Empty")
            iconName: "pin"
            tint: KodosiTheme.tilePurple

            RowLayout {
                spacing: 6

                KButton {
                    visible: root.editingMemory && root.memoryDoc.edited === true
                    compact: true
                    variant: KButton.Ghost
                    text: qsTr("Clear")
                    enabled: root.memoryDoc.saving !== true
                    objectName: "settings.dosi.memory.reset"
                    Accessible.id: objectName
                    onClicked: Models.Dosi.resetMemory()
                }
                KButton {
                    visible: root.editingMemory && root.memoryChanged
                    compact: true
                    variant: KButton.Primary
                    text: qsTr("Save")
                    enabled: root.memoryDoc.saving !== true && !root.memoryOverLimit
                    objectName: "settings.dosi.memory.save"
                    Accessible.id: objectName
                    onClicked: Models.Dosi.saveMemory(root.memoryDraft)
                }
                KButton {
                    visible: !(root.editingMemory && root.memoryChanged)
                    compact: true
                    text: root.editingMemory ? qsTr("Done") : qsTr("Edit")
                    enabled: root.memoryDoc.loaded === true
                    objectName: "settings.dosi.memory.edit"
                    Accessible.id: objectName
                    onClicked: {
                        root.editingMemory = !root.editingMemory
                        if (root.editingMemory)
                            Models.Dosi.loadMemory()
                    }
                }
            }
        }
    }
    ColumnLayout {
        Layout.fillWidth: true
        visible: Models.DesktopState.dosiOn && root.editingMemory
        spacing: 6

        Item {
            Layout.fillWidth: true
            Layout.preferredHeight: Math.min(360, Math.max(180, memoryEditor.contentHeight + 22))
            opacity: memoryUnfold.progress
            transform: Arrive { id: memoryUnfold; rise: 6 }
            onVisibleChanged: {
                if (visible)
                    memoryUnfold.play()
            }

            Well {
                anchors.fill: parent
                radius: KodosiTheme.radiusLg
            }
            ScrollView {
                id: memoryEditor
                anchors.fill: parent
                anchors.margins: 10

                TextArea {
                    text: root.memoryDraft
                    enabled: root.memoryDoc.loaded === true
                    color: KodosiTheme.ink
                    selectionColor: KodosiTheme.accent
                    selectedTextColor: KodosiTheme.accentInk
                    font.family: "monospace"
                    font.pixelSize: KodosiTheme.fontFootnote
                    wrapMode: TextEdit.Wrap
                    background: null
                    objectName: "settings.dosi.memory"
                    Accessible.id: objectName
                    Accessible.name: qsTr("Memory")
                    onTextChanged: root.memoryDraft = text
                }
            }
        }
        PlainLabel {
            Layout.fillWidth: true
            Layout.leftMargin: 4
            Layout.rightMargin: 4
            text: qsTr("%1/%2 lines · %3/%4 KB")
                .arg(root.memoryLines)
                .arg(root.maxMemoryLines)
                .arg((root.memoryBytes / 1024).toFixed(1))
                .arg(root.maxMemoryKB)
            color: root.memoryOverLimit ? KodosiTheme.danger : KodosiTheme.inkFaint
            font.pixelSize: KodosiTheme.fontCaption
            objectName: "settings.dosi.memory.usage"
        }
    }
    ListGroup {
        Layout.fillWidth: true
        visible: Models.DesktopState.dosiOn

        ListRow {
            title: qsTr("Dosi's folder")
            subtitle: root.details.folder || ""
            iconName: "folder"
            tint: KodosiTheme.tileAmber

            KButton {
                compact: true
                text: qsTr("Open")
                enabled: (root.details.folder || "").length > 0
                objectName: "settings.dosi.folder"
                Accessible.id: objectName
                onClicked: Models.DesktopFiles.openPath(root.details.folder)
            }
        }
        ListRow {
            title: qsTr("Chat")
            subtitle: root.details.conversation || ""
            iconName: "chat"
            tint: KodosiTheme.tileOrange

            KButton {
                id: renew
                compact: true
                text: qsTr("New chat")
                enabled: !Models.Dosi.empty
                objectName: "settings.dosi.renew"
                Accessible.id: objectName
                onClicked: confirm.open()

                KPopover {
                    id: confirm

                    x: renew.width - width
                    y: renew.height + 8
                    transformOrigin: Popup.TopRight
                    width: 280
                    padding: 14

                    contentItem: ColumnLayout {
                        spacing: 10

                        PlainLabel {
                            text: qsTr("Start a new chat?")
                            font.pixelSize: KodosiTheme.fontHeadline
                            font.weight: Font.DemiBold
                        }
                        PlainLabel {
                            Layout.fillWidth: true
                            text: qsTr("Dosi forgets this chat, here and on your other computers.")
                            color: KodosiTheme.inkMuted
                            font.pixelSize: KodosiTheme.fontFootnote
                            wrapMode: Text.WordWrap
                        }
                        RowLayout {
                            spacing: 6

                            Item { Layout.fillWidth: true }
                            KButton { compact: true; text: qsTr("Cancel"); onClicked: confirm.close() }
                            KButton {
                                compact: true
                                variant: KButton.Danger
                                text: qsTr("Start new chat")
                                onClicked: {
                                    confirm.close()
                                    Models.Dosi.renew()
                                }
                            }
                        }
                    }
                }
            }
        }
        ListRow {
            title: qsTr("Full access")
            subtitle: qsTr("Dosi uses all its agent's tools without asking.")
            iconName: "check"
            tint: KodosiTheme.tileGreen
        }
    }
    PlainLabel {
        Layout.fillWidth: true
        visible: Models.DesktopState.dosiOn && text.length > 0
        text: root.instructions.message || root.memoryDoc.message || ""
        color: KodosiTheme.danger
        wrapMode: Text.WordWrap
    }
}
