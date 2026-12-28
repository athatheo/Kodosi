pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// Starts an agent or a terminal: the window that will open, with every choice as a key in its first line.
ColumnLayout {
    id: root

    property bool centered: false
    property bool inSheet: false
    readonly property Look look: KodosiTheme.terminalLook
    property string projectId: ""
    property string launchRequest: ""
    readonly property font commandFont: Qt.font({ family: "monospace", pixelSize: KodosiTheme.fontBody, weight: Font.Medium })
    readonly property list<KeyPopup> menus: [where.dropdown, folderKey.dropdown, accountKey.dropdown, modelKey.dropdown, modesKey.dropdown, projectKey.dropdown]

    readonly property var computers: Models.Devices.computers
    readonly property Models.LaunchDraft draft: Models.SessionActions.draft
    readonly property string computer: draft.computer
        ?? (computers.some(entry => entry.deviceId === Models.DesktopSettings.lastComputer) ? Models.DesktopSettings.lastComputer : "")
    readonly property bool available: !computer || (Models.Account.online && computers.some(entry => entry.deviceId === computer))
    readonly property string computerName: computer
        ? Models.Devices.devices.find(entry => entry.deviceId === computer)?.label || computer.slice(0, 8)
        : qsTr("This computer")
    readonly property var launcher: Models.Launcher.of(computer)
    readonly property string pickedFolder: draft.folders[computer] || draft.keptFolder(computer, projectId)
    readonly property string projectTarget: visible && available && projectId && !pickedFolder ? computer + "/" + projectId : ""
    property var projectFolder
    property bool retryFolder: false
    readonly property bool folderReady: !projectId || !!pickedFolder || projectFolder !== undefined
    readonly property string directory: pickedFolder || projectFolder
        || (folderReady ? (computer ? launcher.places.recent?.[0] ?? "" : Models.DesktopSettings.workingDirectory) : "")
    readonly property bool installs: chosen.info !== null && !chosen.installed
    readonly property bool ready: available && folderReady && (!chosen.info ? chosen.agent.length === 0 : installs ? !!chosen.info.install : !!chosen.plan?.start)
    readonly property string userId: Models.Account.userId

    signal closeRequested
    signal started

    AgentChoice {
        id: chosen

        launcher: root.launcher
        agent: root.launcher.choice.agent || ""
        onAgentChanged: root.closeMenus()
    }
    Models.AgentsLook {
        launcher: root.launcher
        models: chosen.agent
        plan: chosen.agent
        active: root.available && root.visible
    }

    /// Gives the prompt the keyboard while this launcher is what the person is at: shown, and not under a sheet.
    function focusPrompt(): void {
        if (visible && (inSheet || !Models.Windows.modalOpen))
            promptInput.forceActiveFocus()
    }
    /// The prompt gets the keys back, unless another menu opened instead.
    function menuClosed(): void {
        if (!menus.some(menu => menu.opened))
            focusPrompt()
    }
    function closeMenus(): void {
        for (const menu of menus ?? [])
            menu.close()
    }
    function showDraft(): void {
        const prompt = promptInput.command ? draft.command : draft.prompt
        if (promptInput.text !== prompt) {
            promptInput.text = prompt
            promptInput.cursorPosition = promptInput.length
        }
    }
    function start(): void {
        if (!ready || Models.SessionActions.starting)
            return
        launchRequest = Models.SessionActions.launch(computer, directory, projectId, chosen.installed ? chosen.plan.start : ({}),
            installs ? chosen.info.install : "")
    }
    function listFolders(): void {
        if (available)
            launcher.listFolders()
    }
    function loadProjectFolder(): void {
        retryFolder = false
        projectFolder = undefined
        if (projectTarget)
            launcher.loadProjectFolder(projectId)
    }

    spacing: centered ? 24 : 16

    Component.onCompleted: {
        showDraft()
        listFolders()
    }
    onComputerChanged: {
        closeMenus()
        listFolders()
    }
    onAvailableChanged: {
        if (available && visible)
            listFolders()
        else if (!available && !where.dropdown.opened)
            closeMenus()
    }
    onProjectTargetChanged: loadProjectFolder()
    onProjectIdChanged: launchRequest = ""
    onUserIdChanged: projectId = ""
    onVisibleChanged: {
        launchRequest = ""
        if (visible) {
            listFolders()
            focusPrompt()
        }
    }

    Instantiator {
        model: root.menus

        Connections {
            required property KeyPopup modelData

            target: modelData

            function onOpenedChanged() {
                if (!modelData.opened)
                    root.menuClosed()
            }
        }
    }
    Connections {
        target: root.launcher

        function onProjectFolderReceived(projectId: string, path: var) {
            if (!root.projectTarget || projectId !== root.projectId)
                return
            root.retryFolder = path === undefined
            root.projectFolder = path
        }
    }
    Connections {
        target: Models.DesktopFiles

        function onDirectoryPicked(purpose: string, path: string) {
            if (purpose === "launcher" && root.visible && !root.computer)
                root.draft.setFolder("", path)
        }
    }
    Connections {
        target: root.draft

        function onChanged() {
            root.showDraft()
        }
    }
    Connections {
        target: Models.SessionActions

        function onLaunched(id: string) {
            if (id === root.launchRequest) {
                root.launchRequest = ""
                root.projectId = ""
                root.started()
            }
        }
    }

    Item {
        id: preview

        readonly property real bodyHeight: Math.max(root.centered ? 124 : 92, terminalBody.implicitHeight + 32)

        component CommandWord: Text {
            height: KodosiTheme.scaled(26)
            verticalAlignment: Text.AlignVCenter
            textFormat: Text.PlainText
            elide: Text.ElideMiddle
            font: root.commandFont
        }

        Layout.alignment: root.centered ? Qt.AlignHCenter : Qt.AlignLeft
        Layout.preferredWidth: Math.min(560, root.width)
        implicitHeight: band.height + bodyHeight

        Raised {
            anchors.fill: parent
            radius: KodosiTheme.radiusLg
            fill: root.look.terminal
            rim: false
        }
        Rectangle {
            id: band

            width: parent.width
            height: 42
            topLeftRadius: KodosiTheme.radiusLg
            topRightRadius: KodosiTheme.radiusLg
            color: root.look.band

            LauncherTabs {
                anchors.fill: parent
                agents: root.launcher.agents
                agent: chosen.agent
                look: root.look
                onPicked: agent => {
                    root.draft.selectComputer(root.computer)
                    root.launcher.chooseAgent(agent)
                    root.focusPrompt()
                }
            }
            Row {
                anchors.right: parent.right
                anchors.rightMargin: where.chooses || where.offline || root.inSheet ? 6 : 12
                anchors.verticalCenter: parent.verticalCenter
                anchors.verticalCenterOffset: 2
                spacing: 5

                LauncherComputer {
                    id: where

                    anchors.verticalCenter: parent.verticalCenter
                    computer: root.computer
                    name: root.computerName
                    offline: !root.available || (!Models.Account.online && Models.Devices.hasOtherDevices)
                    look: root.look
                    onPicked: computer => {
                        root.draft.selectComputer(computer)
                        Models.DesktopSettings.lastComputer = computer
                    }
                }
                KIconButton {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: root.inSheet
                    glyph: "close"
                    terminalLook: root.look
                    size: 26
                    Accessible.name: qsTr("Close")
                    onClicked: root.closeRequested()
                }
            }
        }
        TapHandler {
            id: bodyTap

            onTapped: eventPoint => {
                if (!commandLine.contains(commandLine.mapFromItem(bodyTap.parent, eventPoint.position)))
                    root.focusPrompt()
            }
        }
        Column {
            id: terminalBody

            x: 16
            y: band.height + 14
            width: preview.width - 32
            spacing: 8

            Item {
                id: commandLine

                property real rowEnd: 0
                property real rowTop: 0
                readonly property bool inline: chosen.info === null && width - rowEnd >= Math.max(120, promptInput.fitWidth)

                width: parent.width
                implicitHeight: !promptInput.visible ? keys.height
                    : inline ? Math.max(keys.height, rowTop + promptScroll.height) : keys.height + 6 + promptScroll.height

                Flow {
                    id: keys

                    width: parent.width
                    spacing: 6
                    onPositioningComplete: {
                        const shown = Array.from(children).filter(child => child.visible && child.width > 0)
                        commandLine.rowTop = Math.max(0, ...shown.map(child => child.y))
                        commandLine.rowEnd = spacing
                            + Math.max(0, ...shown.filter(child => child.y === commandLine.rowTop).map(child => child.x + child.width))
                    }

                    LauncherFolderKey {
                        id: folderKey

                        enabled: root.available
                        launcher: root.launcher
                        computer: root.computer
                        computerName: root.computerName
                        directory: root.directory
                        onPicked: path => root.draft.setFolder(root.computer, path)
                    }
                    CommandWord {
                        text: "❯"
                        color: root.look.accent
                        Accessible.ignored: true
                    }
                    CommandWord {
                        visible: chosen.installed
                        text: chosen.info?.program ?? ""
                        color: KodosiTheme.mix(Identity.kindTint(chosen.agent), root.look.ink, 0.35)
                    }
                    UsageDial {
                        visible: !accountKey.visible && limit !== null
                        limit: chosen.usage
                        look: root.look
                        size: KodosiTheme.scaled(24)
                        ToolTip.visible: usageHover.hovered
                        ToolTip.text: limit ? Models.Launcher.spokenWithReset(limit, Date.now()) : ""
                        ToolTip.delay: Tip.delay

                        HoverHandler { id: usageHover }
                    }
                    LauncherAccountKey {
                        id: accountKey

                        choice: chosen
                    }
                    LauncherModelKey {
                        id: modelKey

                        choice: chosen
                    }
                    LauncherModesKey {
                        id: modesKey

                        choice: chosen
                    }
                    CommandWord {
                        visible: root.installs
                        text: chosen.info?.install ?? ""
                        color: root.look.inkMuted
                    }
                    Item {
                        visible: root.installs
                        width: 12
                        height: KodosiTheme.scaled(26)

                        CursorBlock {
                            anchors.centerIn: parent
                            width: 9
                            height: 18
                            blinks: true
                            color: root.look.accent
                        }
                    }
                }
                KScrollView {
                    id: promptScroll

                    visible: !root.installs
                    x: commandLine.inline ? commandLine.rowEnd : 0
                    y: commandLine.inline ? commandLine.rowTop : keys.height + 6
                    width: commandLine.inline ? commandLine.width - commandLine.rowEnd : commandLine.width
                    height: Math.min(Math.ceil(promptInput.implicitHeight), KodosiTheme.scaled(160))
                    contentWidth: availableWidth

                    LauncherPrompt {
                        id: promptInput

                        command: chosen.agent.length === 0
                        hint: chosen.info ? qsTr("Type a task") : qsTr("Type a command")
                        clearsOnEscape: !root.inSheet
                        Accessible.name: chosen.info ? qsTr("First prompt") : qsTr("Command")
                        onCommandChanged: root.showDraft()
                        onTextChanged: root.draft.edit(command, text, root.computer, root.directory, root.projectId)
                        onSubmitted: root.start()
                    }
                }
            }
        }
    }

    RowLayout {
        Layout.alignment: root.centered ? Qt.AlignHCenter : Qt.AlignLeft
        spacing: 10

        LauncherProjectKey {
            id: projectKey

            enabled: !Models.SessionActions.starting
            project: root.projectId
            onPicked: id => root.projectId = id
        }
        KButton {
            variant: KButton.Primary
            iconName: "return"
            iconTrailing: true
            enabled: (root.ready || root.retryFolder) && !Models.SessionActions.starting
            working: Models.SessionActions.starting
            text: root.retryFolder ? qsTr("Try again") : !chosen.info ? qsTr("Open a terminal")
                : root.installs ? qsTr("Install %1").arg(chosen.label) : qsTr("Start %1").arg(chosen.label)
            onClicked: root.retryFolder ? root.loadProjectFolder() : root.start()
        }
        KIconButton {
            visible: root.computer.length === 0
            glyph: "history"
            size: 32
            Accessible.name: qsTr("Resume a conversation")
            onClicked: {
                if (AgentOptions.historyProviders.some(entry => entry.value === chosen.agent))
                    Models.ConversationHistory.provider = chosen.agent
                root.closeRequested()
                Ask.history()
            }
        }
    }
}
