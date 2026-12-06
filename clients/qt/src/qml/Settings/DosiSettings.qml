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
    readonly property var userProfile: Models.Dosi.user
    property string draft: ""
    property bool editing: false
    property string userDraft: ""
    property bool editingUser: false
    property bool saved: false
    readonly property bool changed: instructions.loaded === true && draft !== instructions.text
    readonly property bool userChanged: userProfile.loaded === true && userDraft !== userProfile.text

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
        Models.Dosi.loadUser()
        if (agent.length > 0)
            Models.Launcher.loadModels(agent)
    }
    onAgentChanged: {
        if (visible && agent.length > 0)
            Models.Launcher.loadModels(agent)
    }

    Connections {
        function onInstructionsChanged() {
            if (!root.changed || Models.Dosi.instructions.saving === false)
                root.draft = Models.Dosi.instructions.text || ""
        }
        function onUserChanged() {
            if (!root.userChanged || Models.Dosi.user.saving === false)
                root.userDraft = Models.Dosi.user.text || ""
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
            tint: "#d97757"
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
                tint: "#8660d9"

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
        footer: root.editingUser ? qsTr("Saved in USER.md and synced across your computers.") : ""

        ListRow {
            title: qsTr("About you")
            subtitle: root.userProfile.edited === true ? qsTr("Yours") : qsTr("Empty")
            iconName: "doc"
            tint: KodosiTheme.tileBlue

            RowLayout {
                spacing: 6

                KButton {
                    visible: root.editingUser && root.userProfile.edited === true
                    compact: true
                    variant: KButton.Ghost
                    text: qsTr("Clear")
                    enabled: root.userProfile.saving !== true
                    objectName: "settings.dosi.user.reset"
                    Accessible.id: objectName
                    onClicked: Models.Dosi.resetUser()
                }
                KButton {
                    visible: root.editingUser && root.userChanged
                    compact: true
                    variant: KButton.Primary
                    text: qsTr("Save")
                    enabled: root.userProfile.saving !== true
                    objectName: "settings.dosi.user.save"
                    Accessible.id: objectName
                    onClicked: Models.Dosi.saveUser(root.userDraft)
                }
                KButton {
                    visible: !(root.editingUser && root.userChanged)
                    compact: true
                    text: root.editingUser ? qsTr("Done") : qsTr("Edit")
                    enabled: root.userProfile.loaded === true
                    objectName: "settings.dosi.user.edit"
                    Accessible.id: objectName
                    onClicked: {
                        root.editingUser = !root.editingUser
                        if (root.editingUser)
                            Models.Dosi.loadUser()
                    }
                }
            }
        }
    }
    Item {
        Layout.fillWidth: true
        Layout.preferredHeight: Math.min(360, Math.max(180, userEditor.contentHeight + 22))
        visible: Models.DesktopState.dosiOn && root.editingUser
        opacity: userUnfold.progress
        transform: Arrive { id: userUnfold; rise: 6 }
        onVisibleChanged: {
            if (visible)
                userUnfold.play()
        }

        Well {
            anchors.fill: parent
            radius: KodosiTheme.radiusLg
        }
        ScrollView {
            id: userEditor
            anchors.fill: parent
            anchors.margins: 10

            TextArea {
                text: root.userDraft
                enabled: root.userProfile.loaded === true
                color: KodosiTheme.ink
                selectionColor: KodosiTheme.accent
                selectedTextColor: KodosiTheme.accentInk
                font.family: "monospace"
                font.pixelSize: KodosiTheme.fontFootnote
                wrapMode: TextEdit.Wrap
                background: null
                objectName: "settings.dosi.user"
                Accessible.id: objectName
                Accessible.name: qsTr("About you")
                onTextChanged: root.userDraft = text
            }
        }
    }
    ListGroup {
        Layout.fillWidth: true
        visible: Models.DesktopState.dosiOn
        footer: qsTr("Dosi reads these lines in every conversation, on all your computers.")

        ListRow {
            title: qsTr("Memory")
            subtitle: (root.details.memory || []).length === 0 ? qsTr("Dosi keeps nothing about you yet.") : ""
            iconName: "pin"
            tint: KodosiTheme.tilePurple
        }
        Repeater {
            model: root.details.memory || []

            delegate: Item {
                id: line

                required property var modelData

                width: parent ? parent.width : implicitWidth
                implicitHeight: Math.max(44, words.implicitHeight + 18)
                objectName: "settings.dosi.memory." + line.modelData.id
                Accessible.id: objectName

                Rectangle {
                    anchors.top: parent.top
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.leftMargin: 14
                    anchors.rightMargin: 14
                    height: 1
                    color: KodosiTheme.alpha(KodosiTheme.hairline, 0.6)
                }
                RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    anchors.rightMargin: 12
                    spacing: 12

                    Item {
                        Layout.preferredWidth: 26
                        Layout.preferredHeight: 26

                        KIcon {
                            anchors.centerIn: parent
                            width: KodosiTheme.scaled(14)
                            height: KodosiTheme.scaled(14)
                            name: line.modelData.limit === true ? "shield-check" : "pin"
                            color: line.modelData.limit === true ? KodosiTheme.ready : KodosiTheme.inkFaint
                            Accessible.name: line.modelData.limit === true ? qsTr("Limit") : ""
                        }
                    }
                    PlainLabel {
                        id: words

                        Layout.fillWidth: true
                        text: line.modelData.text
                        wrapMode: Text.WordWrap
                    }
                    KIconButton {
                        glyph: "minus-circle"
                        objectName: "settings.dosi.memory.remove." + line.modelData.id
                        Accessible.id: objectName
                        Accessible.name: qsTr("Remove")
                        onClicked: Models.Dosi.forget(line.modelData.id)
                    }
                }
            }
        }
        Item {
            width: parent ? parent.width : implicitWidth
            implicitHeight: 48

            Rectangle {
                anchors.top: parent.top
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.leftMargin: 14
                anchors.rightMargin: 14
                height: 1
                color: KodosiTheme.alpha(KodosiTheme.hairline, 0.6)
            }
            RowLayout {
                anchors.fill: parent
                anchors.leftMargin: 12
                anchors.rightMargin: 12
                spacing: 12

                Item {
                    Layout.preferredWidth: 26
                    Layout.preferredHeight: 26

                    KIcon {
                        anchors.centerIn: parent
                        width: KodosiTheme.scaled(14)
                        height: KodosiTheme.scaled(14)
                        name: "shield-check"
                        color: KodosiTheme.inkFaint
                    }
                }
                KTextField {
                    id: limit

                    Layout.fillWidth: true
                    Layout.preferredHeight: 30
                    placeholderText: qsTr("A limit for Dosi, in your own words")
                    objectName: "settings.dosi.memory.limit"
                    Accessible.id: objectName
                    Accessible.name: placeholderText
                    onAccepted: add.clicked()
                }
                KButton {
                    id: add

                    compact: true
                    text: qsTr("Add")
                    enabled: limit.text.trim().length > 0
                    objectName: "settings.dosi.memory.add"
                    Accessible.id: objectName
                    onClicked: {
                        Models.Dosi.rememberLimit(limit.text.trim())
                        limit.clear()
                    }
                }
            }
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
            tint: "#d97757"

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
            tint: "#2f7d54"
        }
    }
    PlainLabel {
        Layout.fillWidth: true
        visible: Models.DesktopState.dosiOn && text.length > 0
        text: root.instructions.message || root.userProfile.message || ""
        color: KodosiTheme.danger
        wrapMode: Text.WordWrap
    }
}
