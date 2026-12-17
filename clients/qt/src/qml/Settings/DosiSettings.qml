pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

ColumnLayout {
    id: root

    required property KScrollView page
    readonly property var details: Models.Dosi.details
    readonly property var choice: details.setup || ({})
    readonly property var installed: details.agents || []
    readonly property string agent: choice.agent || installed[0] || ""
    readonly property var setup: (choice.picks || []).find(entry => entry.agent === agent) || ({})
    readonly property var info: Models.Launcher.agents.find(entry => entry.agent === agent) || null
    readonly property var modelSet: agent.length > 0 ? Models.Launcher.models[agent] : undefined
    readonly property var efforts: effortsFor(setup.model)
    property bool saved: false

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
        if (agent.length > 0)
            Models.Launcher.loadModels(agent)
    }
    onAgentChanged: {
        if (visible && agent.length > 0)
            Models.Launcher.loadModels(agent)
    }

    Connections {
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
        footer: qsTr("Dosi runs on Claude Code, Codex, or Copilot CLI. Install one, then come back.")

        Repeater {
            model: Models.Launcher.agents.filter(entry => entry.dosi === true)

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
    component FileEditor: ColumnLayout {
        id: field

        required property Models.DosiFile file
        readonly property bool memory: file === Models.Dosi.memory
        readonly property string identifier: "settings.dosi." + file.name
        readonly property string title: memory ? qsTr("Memory") : qsTr("Instructions")
        readonly property var usage: memory && editing ? Models.Dosi.memoryUsage(file.text) : null
        property bool editing: false
        readonly property bool loaded: file.loaded

        onLoadedChanged: {
            if (!loaded)
                editing = false
        }
        Component.onCompleted: {
            if (visible)
                file.load()
        }

        Layout.fillWidth: true
        visible: Models.DesktopState.dosiOn
        spacing: 8
        onVisibleChanged: {
            if (visible)
                file.load()
        }

        ListGroup {
            Layout.fillWidth: true
            footer: !field.editing ? "" : field.memory ? qsTr("Saved in MEMORY.md and synced across your computers.") : qsTr("Saved in SOUL.md and synced across your computers.")

            ListRow {
                title: field.title
                subtitle: field.file.edited ? qsTr("Yours") : field.memory ? qsTr("Empty") : qsTr("Standard")
                iconName: field.memory ? "pin" : "agent"
                tint: field.memory ? KodosiTheme.tilePurple : KodosiTheme.tileTeal

                RowLayout {
                    spacing: 6

                    KButton {
                        visible: field.editing && field.file.edited
                        compact: true
                        variant: KButton.Ghost
                        text: field.memory ? qsTr("Clear") : qsTr("Use the standard ones")
                        enabled: !field.file.saving
                        objectName: field.identifier + ".reset"
                        Accessible.id: objectName
                        onClicked: field.file.restore()
                    }
                    KButton {
                        visible: field.editing && field.file.dirty
                        compact: true
                        variant: KButton.Primary
                        text: qsTr("Save")
                        enabled: !field.file.saving && (!field.usage || field.usage.valid)
                        objectName: field.identifier + ".save"
                        Accessible.id: objectName
                        onClicked: field.file.save()
                    }
                    KButton {
                        visible: !(field.editing && field.file.dirty)
                        compact: true
                        text: field.editing ? qsTr("Done") : qsTr("Edit")
                        enabled: field.loaded
                        objectName: field.identifier + ".edit"
                        Accessible.id: objectName
                        onClicked: {
                            field.editing = !field.editing
                            if (field.editing)
                                field.file.load()
                        }
                    }
                }
            }
        }
        Item {
            Layout.fillWidth: true
            Layout.preferredHeight: Math.min(field.memory ? 360 : 420, Math.max(field.memory ? 180 : 240, input.implicitHeight + 22))
            visible: field.editing && field.loaded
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
            EditorScrollView {
                anchors.fill: parent
                anchors.margins: 10
                page: root.page
                editor: input

                TextArea {
                    id: input
                    text: field.file.text
                    rightPadding: 10
                    color: KodosiTheme.ink
                    selectionColor: KodosiTheme.accent
                    selectedTextColor: KodosiTheme.accentInk
                    font.family: "monospace"
                    font.pixelSize: KodosiTheme.fontFootnote
                    wrapMode: TextEdit.Wrap
                    background: null
                    objectName: field.identifier
                    Accessible.id: objectName
                    Accessible.name: field.title
                    onTextChanged: field.file.text = text
                }
            }
        }
        PlainLabel {
            Layout.fillWidth: true
            Layout.leftMargin: 4
            Layout.rightMargin: 4
            visible: !!field.usage && field.loaded
            text: field.usage ? qsTr("%1/%2 lines · %3/%4 KB")
                .arg(field.usage.lines)
                .arg(field.usage.maxLines)
                .arg((field.usage.bytes / 1024).toFixed(1))
                .arg(field.usage.maxBytes / 1024) : ""
            color: field.usage && !field.usage.valid ? KodosiTheme.danger : KodosiTheme.inkFaint
            font.pixelSize: KodosiTheme.fontCaption
            objectName: field.identifier + ".usage"
        }
        PlainLabel {
            Layout.fillWidth: true
            visible: text.length > 0
            text: field.file.message
            color: KodosiTheme.danger
            wrapMode: Text.WordWrap
        }
    }

    FileEditor { file: Models.Dosi.instructions }
    FileEditor { file: Models.Dosi.memory }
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
}
