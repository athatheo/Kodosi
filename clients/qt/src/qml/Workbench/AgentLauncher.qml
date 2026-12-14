pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import QtQuick.Shapes
import Kodosi.Models 1.0 as Models

ColumnLayout {
    id: root

    property bool centered: false
    property bool inSheet: false
    readonly property Look look: KodosiTheme.terminalLook
    readonly property string folder: Models.DesktopState.launcherFolder
    property string projectId: ""
    property bool showsAll: false
    property string menuKind: ""
    readonly property var menus: ({
        computer: computerPopover, project: projectPopover, folder: folderPopover,
        account: accountPopover, model: modelPopover, modes: modesPopover
    })
    property bool adding: false
    readonly property font commandFont: Qt.font({ family: "monospace", pixelSize: KodosiTheme.fontBody, weight: Font.Medium })
    readonly property string home: Models.DesktopSettings.homeDirectory
    readonly property var computers: Models.Devices.computers
    readonly property var asleep: Models.Devices.asleep
    readonly property bool picksComputer: computers.length > 0 || asleep.length > 0
    readonly property string computer: {
        const wanted = Models.DesktopSettings.lastComputer
        return computers.some(entry => entry.deviceId === wanted) ? wanted : ""
    }
    readonly property string computerName: (computers.find(entry => entry.deviceId === computer) || {}).label || qsTr("This computer")
    readonly property bool offline: !Models.Account.online && Models.Devices.hasOtherDevices
    readonly property var launcher: Models.Launcher.of(computer)
    readonly property var places: launcher.places
    readonly property var choice: root.launcher.choice
    readonly property var agents: root.launcher.agents
    readonly property string agentId: choice.agent || ""
    readonly property var info: agents.find(entry => entry.agent === agentId) || null
    readonly property var modelSet: info ? root.launcher.models[info.agent] : undefined
    readonly property bool loadingModels: info !== null && root.launcher.loadingModels.indexOf(info.agent) >= 0
    readonly property var plan: info ? root.launcher.plans[info.agent] || null : null
    readonly property var account: plan ? plan.account || null : null
    readonly property var accountUsage: info && account ? usageOf(account) : null
    readonly property string modelId: plan ? plan.modelId : ""
    readonly property var model: plan ? plan.model || null : null
    readonly property var efforts: plan ? plan.efforts : []
    readonly property string effortId: plan ? plan.effortId : ""
    readonly property var contexts: plan ? plan.contexts : []
    readonly property string contextId: plan ? plan.contextId : ""
    readonly property bool hasFast: info !== null && info.fast === true
    readonly property bool fast: plan ? plan.fast : false
    readonly property var outputs: plan ? plan.outputs || [] : []
    readonly property string defaultPermissions: info ? info.defaultPermissions : "ask"
    readonly property string defaultOutput: info ? info.defaultOutput : "standard"
    readonly property string permissions: plan ? plan.permissions || defaultPermissions : defaultPermissions
    readonly property string output: plan ? plan.output || defaultOutput : defaultOutput
    readonly property bool chat: plan ? plan.chat === true : false
    readonly property bool ownChat: info !== null && info.ownChat === true
    readonly property string directory: computer.length > 0 ? Models.DesktopState.launcherRemoteFolders[computer] || (places.recent || [])[0] || ""
        : folder || Models.DesktopSettings.effectiveWorkingDirectory
    readonly property string agentLabel: info ? Models.DesktopSettings.agentLabel(info.agent) : ""
    readonly property string folderTitle: folderName(directory)
    readonly property string modelTitle: model ? model.label : modelId
    readonly property int effortLevel: efforts.findIndex(entry => entry.id === effortId)
    readonly property string contextLabel: (contexts.find(entry => entry.id === contextId) || {}).label || ""
    readonly property bool takesWords: !info || info.installed
    readonly property bool listsModels: !modelSet || modelSet.models.length > 0
    readonly property bool ready: !info ? agentId.length === 0 : !info.installed || !!(plan && plan.start)
    readonly property string hint: !info ? qsTr("Type a command") : qsTr("Type a task")
    readonly property var projects: Models.Projects.projects
    readonly property string projectName: projectId
        ? (projects.find(project => project.id === projectId) || {}).name || qsTr("Project unavailable")
        : qsTr("No project")
    readonly property string userId: Models.Account.userId

    signal closeRequested
    signal resumeRequested
    signal started

    function normalizeSlash(path: string): string {
        return path ? path.replace(/\\/g, "/").replace(/\/+$/, "") : ""
    }
    function pathKey(path: string): string {
        const clean = normalizeSlash(path)
        return Qt.platform.os === "windows" ? clean.toLowerCase() : clean
    }
    function tilde(path: string): string {
        const cleanPath = normalizeSlash(path)
        const cleanHome = normalizeSlash(home)
        if (!cleanHome)
            return path
        const pathComparable = pathKey(cleanPath)
        const homeComparable = pathKey(cleanHome)
        return pathComparable === homeComparable ? "~"
            : pathComparable.startsWith(homeComparable + "/") ? "~" + cleanPath.slice(cleanHome.length) : path
    }
    function shown(path: string): string {
        if (computer.length === 0)
            return tilde(path)
        const base = places.home || ""
        const separator = base.indexOf("\\") >= 0 ? "\\" : "/"
        const prefix = base.endsWith(separator) ? base : base + separator
        return !path || path === base ? "~" : base.length > 0 && path.startsWith(prefix) ? "~" + separator + path.slice(prefix.length) : path
    }
    function child(listing: var, name: string): string {
        const separator = (listing.home || "").indexOf("\\") >= 0 ? "\\" : "/"
        return listing.path.endsWith(separator) ? listing.path + name : listing.path + separator + name
    }
    function folderName(path: string): string {
        return shown(path) === "~" ? "~" : Models.Sessions.folderName(path)
    }
    function focusPrompt(): void {
        promptInput.forceActiveFocus()
    }
    function showDraft(): void {
        const prompt = Models.DesktopState.launcherPrompt
        if (promptInput.text !== prompt) {
            promptInput.text = prompt
            promptInput.cursorPosition = promptInput.length
        }
    }
    function start(): void {
        if (!ready)
            return
        if (plan && plan.asksView) {
            viewQuestion.open()
            return
        }
        launch(plan ? plan.start : null)
    }
    function launch(agent: var): void {
        const words = promptInput.text.trim()
        const installed = !!info && info.installed
        const command = !info ? words : installed ? "" : info.install
        if (Models.SessionActions.create("", directory, command, installed ? words : "", projectId, installed ? agent : ({}), computer)) {
            projectId = ""
            Models.DesktopState.clearLauncherDraft()
            root.started()
        }
    }
    function accountTitle(entry: var): string {
        return info && entry ? root.launcher.accountTitle(entry.name, info.program) : ""
    }
    function usageOf(entry: var): var {
        const usage = root.launcher.usage[info.agent + "/" + entry.name]
        return usage ? root.launcher.headline(usage, root.modelId) ?? null : null
    }
    function loadsUsage(entry: var): bool {
        return !!entry && !!entry.identity && !!info && info.reportsUsage === true && root.launcher.loadingUsage
            && !root.launcher.usage[info.agent + "/" + entry.name]
    }
    function accountRows(): var {
        if (!info)
            return []
        const rows = info.accounts.map((entry, place) => {
            const title = accountTitle(entry)
            return { id: entry.name, kind: "choice", title: title,
                subtitle: entry.identity || qsTr("Signs in when it starts"),
                icon: "account", initial: title.charAt(0), key: entry.folder || entry.command, signedIn: !!entry.identity,
                tint: Identity.accountTint(info.agent, place),
                usage: usageOf(entry), loadsUsage: loadsUsage(entry), current: account !== null && entry.name === account.name }
        })
        if (info.addsAccounts)
            rows.push({ id: "menu.add", kind: "action", title: qsTr("Add an account"),
                subtitle: qsTr("Another subscription with its own sign-in"), icon: "slot", glyph: "add" })
        return rows
    }
    function permissionOptions(): var {
        return (info ? info.permissions || [] : []).map(id => ({ id: id, label: AgentOptions.permissionLabel(id), detail: AgentOptions.permissionDetail(agentId, id),
            caution: id === "unrestricted" }))
    }
    function outputOptions(): var {
        return outputs.map(id => ({ id: id, label: AgentOptions.outputLabel(id), detail: AgentOptions.outputDetail(id), caution: false }))
    }
    function effortLevels(): var {
        return efforts.map(entry => ({ id: entry.id, label: Models.DesktopSettings.effortLabel(entry.id) }))
    }
    function folderRows(): var {
        if (computer.length > 0)
            return remoteRows()
        const seen = []
        const seenKeys = []
        const cleanHome = pathKey(home)
        const local = Models.Sessions.sessions.filter(session => session.kind === "local").map(session => session.workingDirectory || "")
        for (const path of [folder, Models.DesktopSettings.effectiveWorkingDirectory].concat(places.recent || []).concat(local)) {
            const key = pathKey(path)
            if (path && key !== cleanHome && seenKeys.indexOf(key) < 0 && seen.length < 7) {
                seen.push(path)
                seenKeys.push(key)
            }
        }
        if (home)
            seen.push(home)
        const cleanDirectory = pathKey(directory)
        return seen.map(path => ({ id: path, kind: "choice", icon: "folder", subtitle: tilde(path), current: pathKey(path) === cleanDirectory,
            title: tilde(path) === "~" ? "~" : Models.Sessions.folderName(path) }))
            .concat([{ id: "menu.choose", kind: "action", title: qsTr("Choose a folder…"), icon: "slot", glyph: "folder" }])
    }
    function remoteRows(): var {
        const listing = launcher.listing
        if (listing.path) {
            const rows = [{ id: "menu.use", kind: "action", title: qsTr("Use %1").arg(folderName(listing.path)), icon: "slot", glyph: "check" }]
            if (launcher.folderError.length > 0)
                rows.push({ id: "menu.failure", kind: "note", title: launcher.folderError })
            if (listing.parent)
                rows.push({ id: "menu.up", kind: "choice", title: folderName(listing.parent), icon: "slot", glyph: "arrow-up" })
            return rows.concat(listing.folders.map(name => ({ id: "folder:" + name, kind: "choice", title: name, icon: "folder" })))
        }
        const rows = (places.recent || []).map(path => ({ id: path, kind: "choice", icon: "folder", subtitle: shown(path),
            current: path === directory, title: folderName(path) }))
        if (!places.home)
            rows.push({ id: "menu.asking", kind: "note", working: launcher.folderError.length === 0,
                title: launcher.folderError.length > 0 ? launcher.folderError : qsTr("Asking %1 for its folders").arg(computerName) })
        return rows.concat([{ id: "menu.choose", kind: "action", title: qsTr("Choose a folder…"), icon: "slot", glyph: "folder" }])
    }
    function computerRows(): var {
        return [{ id: "menu.here", kind: "choice", icon: "device", glyph: Models.Devices.computerIcons[""], title: qsTr("This computer"),
            current: computer.length === 0 }]
            .concat(computers.map(entry => ({ id: entry.deviceId, kind: "choice", icon: "device", glyph: Models.Devices.computerIcons[entry.deviceId],
                title: entry.label, current: entry.deviceId === computer })))
            .concat(asleep.map(entry => {
                const waking = (Models.Devices.power[entry.deviceId] || {}).busy === "waking"
                return { id: "menu.wake." + entry.deviceId, kind: waking ? "note" : "action", icon: "device",
                    glyph: Models.Devices.computerIcons[entry.deviceId], working: waking,
                    title: waking ? qsTr("Waking %1…").arg(entry.label) : qsTr("Wake %1").arg(entry.label) }
            }))
    }
    function toggleMenu(kind: string): void {
        if (menuKind === kind) {
            closeMenu()
            return
        }
        adding = false
        menuKind = kind
        if (kind === "account")
            root.launcher.refreshUsage()
        if (kind === "model")
            root.launcher.loadModels(agentId, true)
        menus[kind].open()
    }
    function closeMenu(): void {
        menuKind = ""
        adding = false
        for (const item of Object.values(menus)) {
            if (item.visible)
                item.close()
        }
        if (computer.length > 0)
            launcher.closeFolders()
        promptInput.forceActiveFocus()
    }
    function pick(kind: string, id: string): void {
        if (kind === "computer") {
            if (id.startsWith("menu.wake.")) {
                Models.Devices.wake(id.slice(10))
                return
            }
            Models.DesktopSettings.lastComputer = id === "menu.here" ? "" : id
        } else if (kind === "project") {
            projectId = id
        } else if (kind === "folder" && computer.length > 0) {
            const listing = launcher.listing
            if (id === "menu.choose") {
                launcher.listFolders(places.home || "", true)
                return
            }
            if (id === "menu.up") {
                launcher.listFolders(listing.parent, true)
                return
            }
            if (id.startsWith("folder:")) {
                launcher.listFolders(child(listing, id.slice(7)), true)
                return
            }
            Models.DesktopState.setLauncherRemoteFolder(computer, id === "menu.use" ? listing.path : id)
        } else if (kind === "folder") {
            if (id === "menu.choose") {
                closeMenu()
                Models.DesktopFiles.requestDirectory("launcher", directory)
                return
            }
            Models.DesktopState.launcherFolder = id
        } else if (kind === "account") {
            if (id === "menu.add") {
                adding = true
                accountName.text = ""
                accountName.forceActiveFocus()
                return
            }
            root.launcher.choose("account", info.agent, id)
        } else if (kind === "model") {
            root.launcher.choose("model", info.agent, id === "menu.default" ? "" : id)
        } else if (kind === "effort" || kind === "context") {
            root.launcher.choose(kind, info.agent, id)
        } else if (kind === "permissions" || kind === "output") {
            root.launcher.choose(kind, info.agent, id)
            return
        } else if (kind === "chat") {
            root.launcher.choose(kind, info.agent, id === "chat")
            return
        }
        closeMenu()
    }

    function askFolders(): void {
        root.launcher.listFolders()
    }

    spacing: centered ? 24 : 16
    objectName: "launcher"
    Accessible.id: objectName

    Component.onCompleted: {
        showDraft()
        askFolders()
        root.launcher.refresh(false)
        if (visible)
            root.launcher.refreshUsage()
        root.launcher.loadModels(agentId)
    }
    onComputerChanged: {
        askFolders()
        if (menuKind.length > 0)
            closeMenu()
        root.launcher.refresh(false)
        if (visible)
            root.launcher.refreshUsage()
    }
    onUserIdChanged: projectId = ""
    onVisibleChanged: {
        if (visible) {
            askFolders()
            root.launcher.refresh(false)
            root.launcher.refreshUsage()
            promptInput.forceActiveFocus()
        }
    }
    onAgentIdChanged: {
        closeMenu()
        root.launcher.loadModels(agentId)
        promptInput.forceActiveFocus()
    }
    onInfoChanged: root.launcher.loadModels(agentId)

    Connections {
        target: root.launcher

        function onUsageSourcesChanged() {
            if (root.visible)
                root.launcher.refreshUsage()
        }
        function onAccountAdded(agent: string, name: string) {
            root.closeMenu()
        }
        function onFoldersChanged() {
            if (folderPopover.visible)
                folderList.reset()
        }
    }
    Connections {
        target: Models.DesktopFiles

        function onDirectoryPicked(purpose: string, path: string) {
            if (purpose === "launcher" && root.visible)
                Models.DesktopState.launcherFolder = path
        }
    }
    Connections {
        target: Models.DesktopState

        function onLauncherDraftChanged() {
            root.showDraft()
        }
    }
    Connections {
        target: Qt.application

        function onStateChanged() {
            if (Qt.application.state === Qt.ApplicationActive)
                root.launcher.refresh(false)
        }
    }

    component CommandWord: Text {
        textFormat: Text.PlainText
        elide: Text.ElideMiddle
    }

    Item {
        id: preview

        readonly property real bodyHeight: Math.max(root.centered ? 124 : 92, terminalBody.implicitHeight + 32)

        Layout.alignment: root.centered ? Qt.AlignHCenter : Qt.AlignLeft
        Layout.preferredWidth: Math.min(560, root.width)
        implicitHeight: band.height + bodyHeight
        objectName: "launcher.preview"
        Accessible.id: objectName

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

            Shape {
                id: tab

                readonly property Item current: tabs.count > 0
                    ? tabs.itemAt(Math.max(0, tabsRow.items.findIndex(entry => entry.id === root.agentId))) : null

                visible: current !== null
                x: current ? tabsRow.x + current.x : 0
                y: band.height - height
                width: current ? current.width : 0
                height: 34
                preferredRendererType: Shape.CurveRenderer

                Behavior on x { NumberAnimation { duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot } }
                Behavior on width { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }

                ShapePath {
                    fillColor: root.look.terminal
                    strokeColor: "transparent"
                    startX: -8
                    startY: tab.height
                    PathQuad { x: 0; y: tab.height - 8; controlX: 0; controlY: tab.height }
                    PathLine { x: 0; y: 9 }
                    PathQuad { x: 9; y: 0; controlX: 0; controlY: 0 }
                    PathLine { x: tab.width - 9; y: 0 }
                    PathQuad { x: tab.width; y: 9; controlX: tab.width; controlY: 0 }
                    PathLine { x: tab.width; y: tab.height - 8 }
                    PathQuad { x: tab.width + 8; y: tab.height; controlX: tab.width; controlY: tab.height }
                }
            }
            Row {
                id: tabsRow

                readonly property var items: [{ id: "", kind: "shell", installed: true }]
                    .concat(root.agents.filter(entry => entry.installed || root.showsAll || entry.agent === root.agentId)
                        .map(entry => ({ id: entry.agent, kind: entry.agent, installed: entry.installed })))
                readonly property int hidden: root.agents.filter(entry => !entry.installed && entry.agent !== root.agentId).length

                x: 10
                y: band.height - height
                height: 34
                spacing: 2
                objectName: "launcher.agents"
                Accessible.role: Accessible.PageTabList
                Accessible.name: qsTr("Agents")

                Repeater {
                    id: tabs
                    model: tabsRow.items

                    AbstractButton {
                        id: mark

                        required property var modelData
                        readonly property bool selected: modelData.id === root.agentId
                        readonly property string title: modelData.kind === "shell" ? qsTr("Terminal") : Models.DesktopSettings.agentLabel(modelData.kind)

                        objectName: "launcher.agent." + (modelData.id || "shell")
                        Accessible.id: objectName
                        Accessible.name: title
                        Accessible.role: Accessible.PageTab
                        Accessible.selected: selected
                        ToolTip.visible: hovered && !selected
                        ToolTip.delay: Tip.delay
                        ToolTip.text: modelData.installed ? title : qsTr("%1 is not on this computer").arg(title)
                        activeFocusOnTab: true
                        hoverEnabled: true
                        height: tabsRow.height
                        width: markRow.implicitWidth + (selected ? 24 : 16)
                        scale: pressed ? 0.96 : 1
                        clip: true

                        Behavior on width { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
                        onSelectedChanged: {
                            if (selected && !KodosiTheme.reduceMotion)
                                squash.restart()
                        }
                        Squash {
                            id: squash
                            shape: markShape
                        }

                        contentItem: Item {
                            Row {
                                id: markRow
                                anchors.verticalCenter: parent.verticalCenter
                                anchors.verticalCenterOffset: 1
                                x: mark.selected ? 12 : 8
                                spacing: 7

                                AgentMark {
                                    anchors.verticalCenter: parent.verticalCenter
                                    program: mark.modelData.kind === "shell" ? "" : mark.modelData.kind
                                    asleep: !mark.modelData.installed
                                    size: 18
                                    transform: Scale { id: markShape; origin.x: 9; origin.y: 9 }
                                }
                                PlainLabel {
                                    anchors.verticalCenter: parent.verticalCenter
                                    visible: mark.selected
                                    text: mark.title
                                    color: mark.modelData.installed ? root.look.ink : root.look.inkMuted
                                    font.pixelSize: KodosiTheme.fontBody
                                    font.weight: Font.DemiBold
                                }
                            }
                        }
                        background: Item {
                            Rectangle {
                                x: 0
                                y: 2
                                width: parent.width
                                height: parent.height - 4
                                radius: KodosiTheme.radiusSm
                                color: mark.hovered && !mark.selected ? root.look.bandHover : "transparent"
                                border.width: mark.visualFocus ? 1.5 : 0
                                border.color: root.look.accent

                                Behavior on color { ColorAnimation { duration: KodosiTheme.motionHover } }
                            }
                        }
                        onClicked: {
                            root.launcher.chooseAgent(modelData.id)
                            promptInput.forceActiveFocus()
                        }
                    }
                }
                AbstractButton {
                    id: more

                    visible: tabsRow.hidden > 0
                    objectName: "launcher.more"
                    Accessible.id: objectName
                    Accessible.name: qsTr("More agents")
                    ToolTip.visible: hovered
                    ToolTip.delay: Tip.delay
                    ToolTip.text: root.showsAll ? qsTr("Hide agents that are not on this computer") : qsTr("Show %1 more agents").arg(tabsRow.hidden)
                    activeFocusOnTab: true
                    hoverEnabled: true
                    width: 30
                    height: tabsRow.height
                    onClicked: root.showsAll = !root.showsAll

                    contentItem: Item {
                        KIcon {
                            anchors.centerIn: parent
                            width: 13
                            height: 13
                            name: "add"
                            color: more.hovered ? root.look.ink : root.look.inkMuted
                            rotation: root.showsAll ? 45 : 0

                            Behavior on rotation { NumberAnimation { duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot } }
                        }
                    }
                    background: Rectangle {
                        y: 2
                        height: parent.height - 4
                        radius: KodosiTheme.radiusSm
                        color: more.hovered ? root.look.bandHover : "transparent"
                        border.width: more.visualFocus ? 1.5 : 0
                        border.color: root.look.accent
                    }
                }
            }
            Row {
                anchors.right: parent.right
                anchors.rightMargin: root.picksComputer || root.offline || root.inSheet ? 6 : 12
                anchors.verticalCenter: parent.verticalCenter
                anchors.verticalCenterOffset: 2
                spacing: 5
                objectName: "launcher.place"

                AbstractButton {
                    id: computerKey

                    readonly property bool open: root.menuKind === "computer"

                    anchors.verticalCenter: parent.verticalCenter
                    visible: root.picksComputer
                    objectName: "launcher.computer"
                    Accessible.id: objectName
                    Accessible.name: qsTr("Computer")
                    Accessible.description: root.computerName
                    ToolTip.visible: hovered && !open
                    ToolTip.delay: Tip.delay
                    ToolTip.text: qsTr("Computer")
                    activeFocusOnTab: true
                    hoverEnabled: true
                    height: KodosiTheme.scaled(26)
                    leftPadding: 8
                    rightPadding: 8
                    scale: pressed ? 0.96 : 1
                    onClicked: root.toggleMenu("computer")

                    contentItem: Row {
                        spacing: 5

                        KIcon { anchors.verticalCenter: parent.verticalCenter; width: KodosiTheme.scaled(13); height: KodosiTheme.scaled(13); name: Models.Devices.computerIcons[root.computer] || "machines"; color: root.look.inkMuted }
                        PlainLabel {
                            anchors.verticalCenter: parent.verticalCenter
                            width: Math.min(implicitWidth, 150)
                            text: root.computerName
                            elide: Text.ElideRight
                            color: computerKey.hovered || computerKey.open ? root.look.ink : root.look.inkMuted
                            font.pixelSize: KodosiTheme.fontFootnote
                        }
                        KIcon {
                            anchors.verticalCenter: parent.verticalCenter
                            width: KodosiTheme.scaled(11)
                            height: KodosiTheme.scaled(11)
                            name: "chevron-down"
                            color: computerKey.open ? root.look.accent : root.look.inkMuted
                            rotation: computerKey.open ? 180 : 0

                            Behavior on rotation { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
                        }
                    }
                    background: Rectangle {
                        radius: KodosiTheme.radiusSm
                        color: computerKey.hovered || computerKey.open ? root.look.bandHover : "transparent"
                        border.width: computerKey.visualFocus ? 1.5 : 0
                        border.color: root.look.accent

                        Behavior on color { ColorAnimation { duration: KodosiTheme.motionHover } }
                    }
                }
                KIcon {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: !root.picksComputer
                    width: KodosiTheme.scaled(13)
                    height: KodosiTheme.scaled(13)
                    name: Models.Devices.computerIcons[""]
                    color: root.look.inkMuted
                }
                PlainLabel {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: !root.picksComputer
                    text: qsTr("This computer")
                    color: root.look.inkMuted
                    font.pixelSize: KodosiTheme.fontFootnote
                }
                PlainLabel {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: root.offline
                    text: "·"
                    color: root.look.inkMuted
                    font.pixelSize: KodosiTheme.fontFootnote
                }
                PlainLabel {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: root.offline
                    objectName: "launcher.offline"
                    Accessible.id: objectName
                    text: qsTr("Offline")
                    color: root.look.caution
                    font.pixelSize: KodosiTheme.fontFootnote
                }
                KButton {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: root.offline
                    compact: true
                    terminalLook: root.look
                    variant: KButton.Ghost
                    text: qsTr("Try again")
                    objectName: "launcher.offline.retry"
                    Accessible.id: objectName

                    onClicked: Models.Account.retryConnection()
                }
                KIconButton {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: root.inSheet
                    glyph: "close"
                    terminalLook: root.look
                    size: 26
                    objectName: "launcher.close"
                    Accessible.id: objectName
                    Accessible.name: qsTr("Close")

                    onClicked: root.closeRequested()
                }
            }
        }
        TapHandler {
            id: bodyTap

            onTapped: eventPoint => {
                if (!commandLine.contains(commandLine.mapFromItem(bodyTap.parent, eventPoint.position)))
                    promptInput.forceActiveFocus()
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
                readonly property bool inline: root.info === null && width - rowEnd >= Math.max(120, promptInput.fitWidth)

                width: parent.width
                implicitHeight: !promptInput.visible ? keys.height
                    : inline ? Math.max(keys.height, rowTop + promptInput.height) : keys.height + 6 + promptInput.height

                Flow {
                    id: keys

                    width: parent.width
                    spacing: 6
                    onPositioningComplete: {
                        let end = 0
                        let top = 0
                        for (const child of children) {
                            if (!child.visible || child.width <= 0)
                                continue
                            if (child.y > top) {
                                top = child.y
                                end = 0
                            }
                            if (child.y === top)
                                end = Math.max(end, child.x + child.width)
                        }
                        commandLine.rowEnd = end + spacing
                        commandLine.rowTop = top
                    }

                    PickerKey {
                        id: folderKey

                        title: root.folderTitle
                        open: root.menuKind === "folder"
                        objectName: "launcher.folder"
                        Accessible.id: objectName
                        Accessible.name: qsTr("Folder")
                        ToolTip.visible: hovered && !open
                        ToolTip.text: root.shown(root.directory)
                        ToolTip.delay: Tip.delay
                        glyph: KIcon { width: KodosiTheme.scaled(13); height: KodosiTheme.scaled(13); name: "folder"; solid: true; color: KodosiTheme.tileTeal }
                        onClicked: root.toggleMenu("folder")
                    }
                    Text {
                        height: KodosiTheme.scaled(26)
                        verticalAlignment: Text.AlignVCenter
                        text: "❯"
                        color: root.look.accent
                        font: root.commandFont
                        Accessible.ignored: true
                    }
                    CommandWord {
                        visible: root.info !== null && root.info.installed
                        height: KodosiTheme.scaled(26)
                        verticalAlignment: Text.AlignVCenter
                        text: root.info ? root.info.program : ""
                        color: KodosiTheme.mix(Identity.kindTint(root.agentId), root.look.ink, 0.35)
                        font: root.commandFont
                    }
                    UsageDial {
                        visible: !accountKey.visible && root.accountUsage !== null
                        objectName: "launcher.usage"
                        Accessible.id: objectName
                        limit: root.accountUsage
                        look: root.look
                        size: KodosiTheme.scaled(24)
                        ToolTip.visible: usageHover.hovered
                        ToolTip.text: limit ? Models.Launcher.spokenWithReset(limit, Date.now()) : ""
                        ToolTip.delay: Tip.delay
                        HoverHandler { id: usageHover }
                    }
                    PickerKey {
                        id: accountKey

                        visible: root.info !== null && root.info.installed && (root.info.accounts.length > 1 || root.info.addsAccounts)
                        title: root.accountTitle(root.account)
                        open: root.menuKind === "account"
                        objectName: "launcher.account"
                        Accessible.id: objectName
                        Accessible.name: qsTr("Account")
                        ToolTip.visible: hovered && !open && ToolTip.text.length > 0
                        ToolTip.text: [root.account ? root.account.identity || "" : "", root.accountUsage ? root.accountUsage.spoken : ""]
                            .filter(part => part.length > 0).join("\n")
                        ToolTip.delay: Tip.delay
                        glyph: AccountMark {
                            size: root.accountUsage || loading ? 20 : 16
                            Behavior on size { NumberAnimation { duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot } }
                            initial: accountKey.title.charAt(0)
                            key: root.account ? root.account.folder || root.account.command : ""
                            signedIn: !!root.account && !!root.account.identity
                            usage: root.accountUsage
                            loading: root.loadsUsage(root.account)
                            tint: root.info && root.account
                                ? Identity.accountTint(root.info.agent, root.info.accounts.findIndex(entry => entry.name === root.account.name))
                                : Identity.personTint(root.account ? root.account.folder || root.account.command : "")
                            look: root.look
                        }
                        onClicked: root.toggleMenu("account")
                    }
                    PickerKey {
                        id: modelKey

                        visible: root.info !== null && root.info.installed && (root.listsModels || root.efforts.length > 0 || root.hasFast)
                        title: root.modelTitle.length > 0 ? root.modelTitle : qsTr("Model")
                        quiet: root.modelTitle.length === 0
                        loading: !root.modelSet && root.loadingModels
                        open: root.menuKind === "model"
                        objectName: "launcher.model"
                        Accessible.id: objectName
                        Accessible.name: qsTr("Model and effort")
                        Accessible.description: [modelKey.title]
                            .concat(root.effortLevel >= 0 ? [Models.DesktopSettings.effortLabel(root.effortId)] : [])
                            .concat(root.contextLabel.length > 0 ? [root.contextLabel] : [])
                            .concat(root.fast ? [qsTr("Fast mode")] : []).join(", ")
                        glyph: KIcon { width: KodosiTheme.scaled(13); height: KodosiTheme.scaled(13); name: "agent"; color: Identity.kindTint(root.agentId) }
                        accessoryShown: root.effortLevel >= 0 || root.contextLabel.length > 0 || root.fast
                        accessory: Row {
                            spacing: 5

                            EffortBars {
                                anchors.verticalCenter: parent.verticalCenter
                                visible: root.effortLevel >= 0
                                level: root.effortLevel
                                count: root.efforts.length
                                barHeight: 10
                                lit: root.look.accent
                                unlit: KodosiTheme.alpha(root.look.ink, 0.2)
                            }
                            PlainLabel {
                                anchors.verticalCenter: parent.verticalCenter
                                visible: root.contextLabel.length > 0
                                text: root.contextLabel
                                color: root.look.inkMuted
                                font.pixelSize: KodosiTheme.fontFootnote
                                font.weight: Font.DemiBold
                            }
                            KIcon {
                                anchors.verticalCenter: parent.verticalCenter
                                visible: root.fast
                                width: KodosiTheme.scaled(11)
                                height: KodosiTheme.scaled(11)
                                name: "bolt"
                                solid: true
                                color: root.look.accent
                            }
                        }
                        onClicked: root.toggleMenu("model")
                    }
                    PickerKey {
                        id: modesKey

                        visible: root.info !== null && root.info.installed
                            && ((root.info.permissions || []).length > 1 || root.outputs.length > 0 || root.info.chat === true)
                        title: qsTr("More")
                        quiet: root.permissions === root.defaultPermissions && root.output === root.defaultOutput && !root.chat
                        open: root.menuKind === "modes"
                        objectName: "launcher.modes"
                        Accessible.id: objectName
                        Accessible.name: qsTr("More")
                        Accessible.description: [AgentOptions.permissionLabel(root.permissions)]
                            .concat(root.outputs.length === 0 ? [] : [AgentOptions.outputLabel(root.output)])
                            .concat(root.chat ? [qsTr("Chat")] : []).join(", ")
                        glyph: KIcon {
                            width: KodosiTheme.scaled(11)
                            height: KodosiTheme.scaled(11)
                            name: "more"
                            color: root.permissions === "unrestricted" ? root.look.caution : Identity.kindTint(root.agentId)
                        }
                        onClicked: root.toggleMenu("modes")
                    }
                    CommandWord {
                        visible: root.info !== null && !root.info.installed
                        height: KodosiTheme.scaled(26)
                        verticalAlignment: Text.AlignVCenter
                        text: root.info ? root.info.install : ""
                        color: root.look.inkMuted
                        font: root.commandFont
                    }
                    Item {
                        visible: !root.takesWords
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
                LauncherPrompt {
                    id: promptInput

                    visible: root.takesWords
                    x: commandLine.inline ? commandLine.rowEnd : 0
                    y: commandLine.inline ? commandLine.rowTop : keys.height + 6
                    width: commandLine.inline ? commandLine.width - commandLine.rowEnd : commandLine.width
                    hint: root.hint
                    clearsOnEscape: !root.inSheet
                    objectName: "launcher.prompt"
                    Accessible.id: objectName
                    Accessible.name: root.info ? qsTr("First prompt") : qsTr("Command")
                    onTextChanged: Models.DesktopState.launcherPrompt = text
                    onSubmitted: root.start()
                }
            }
        }
    }

    RowLayout {
        Layout.alignment: root.centered ? Qt.AlignHCenter : Qt.AlignLeft
        spacing: 10

        PickerKey {
            id: projectKey

            visible: root.projects.length > 0 || root.projectId.length > 0
            enabled: !Models.SessionActions.busy
            title: root.projectName
            open: root.menuKind === "project"
            objectName: "launcher.project"
            Accessible.id: objectName
            Accessible.name: qsTr("Project")
            ToolTip.visible: hovered && !open
            ToolTip.text: Accessible.name
            ToolTip.delay: Tip.delay
            glyph: KIcon { width: KodosiTheme.scaled(14); height: width; name: "projects"; color: root.look.inkMuted }
            onClicked: root.toggleMenu("project")
        }
        KButton {
            objectName: "launcher.start"
            Accessible.id: objectName
            variant: KButton.Primary
            iconName: "return"
            iconTrailing: true
            enabled: root.ready && !Models.SessionActions.busy
            working: Models.SessionActions.busy
            text: !root.info ? qsTr("Open a terminal")
                : root.info.installed ? qsTr("Start %1").arg(Models.DesktopSettings.agentLabel(root.info.agent))
                : qsTr("Install %1").arg(Models.DesktopSettings.agentLabel(root.info.agent))
            onClicked: root.start()
        }
        KIconButton {
            visible: root.computer.length === 0
            glyph: "history"
            size: 32
            objectName: "launcher.resume"
            Accessible.id: objectName
            Accessible.name: qsTr("Resume a conversation")
            ToolTip.visible: hovered
            ToolTip.text: Accessible.name
            onClicked: root.resumeRequested()
        }
    }

    component ChoiceDropdown: LauncherDropdown {
        id: dropdown

        required property string kind
        required property var rows
        onOpened: choices.reset()
        onClosed: {
            if (root.menuKind === dropdown.kind)
                root.closeMenu()
        }
        contentItem: PickerList {
            id: choices
            rows: dropdown.rows
            listWidth: 250
            objectName: "launcher.list." + dropdown.kind
            Accessible.id: objectName
            onPicked: id => root.pick(dropdown.kind, id)
            onClosed: root.closeMenu()
        }
    }
    ChoiceDropdown {
        id: computerPopover
        parent: computerKey
        kind: "computer"
        rows: root.computerRows()
    }
    ChoiceDropdown {
        id: projectPopover
        parent: projectKey
        kind: "project"
        rows: [{ id: "", title: qsTr("No project"), current: !root.projectId }]
            .concat(root.projects.map(project => ({ id: project.id, title: project.name, current: project.id === root.projectId })))
    }
    LauncherDropdown {
        id: folderPopover

        parent: folderKey
        onOpened: {
            folderList.reset()
            root.askFolders()
        }
        onClosed: {
            if (root.menuKind === "folder")
                root.closeMenu()
        }
        contentItem: PickerList {
            id: folderList
            rows: root.folderRows()
            listWidth: root.computer.length > 0 ? 320 : 300
            objectName: "launcher.list.folder"
            Accessible.id: objectName
            onPicked: id => root.pick("folder", id)
            onClosed: root.closeMenu()
        }
    }
    LauncherDropdown {
        id: accountPopover

        parent: accountKey
        onOpened: accountList.reset()
        onClosed: {
            if (root.menuKind === "account")
                root.closeMenu()
        }
        contentItem: Item {
            implicitWidth: root.adding ? 340 : accountList.implicitWidth
            implicitHeight: root.adding ? newAccount.implicitHeight + 28 : accountList.implicitHeight

            PickerList {
                id: accountList
                visible: !root.adding
                width: parent.width
                rows: root.accountRows()
                listWidth: 330
                objectName: "launcher.list.account"
                Accessible.id: objectName
                onPicked: id => root.pick("account", id)
                onClosed: root.closeMenu()
            }
            ColumnLayout {
                id: newAccount

                readonly property string slug: accountName.text.trim().toLowerCase().split(/\s+/).filter(part => part.length > 0).join("-")
                readonly property string base: root.info && root.info.accounts.length > 0 && root.info.accounts[0].folder
                    ? root.info.accounts[0].folder : "~/." + (root.info ? root.info.program : "")

                function submit(): void {
                    if (slug.length > 0 && !root.launcher.addingAccount)
                        root.launcher.addAccount(root.info.agent, accountName.text)
                }

                visible: root.adding
                x: 14
                y: 14
                width: parent.width - 28
                spacing: 8

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 10

                    AccountMark {
                        initial: newAccount.slug.length > 0 ? newAccount.slug.charAt(0) : "+"
                        key: newAccount.base + "-" + newAccount.slug
                        size: 30
                    }
                    KTextField {
                        id: accountName

                        Layout.fillWidth: true
                        placeholderText: qsTr("work, personal…")
                        objectName: "launcher.account.name"
                        Accessible.id: objectName
                        Accessible.name: qsTr("Account name")
                        Keys.onEscapePressed: root.closeMenu()
                        onAccepted: newAccount.submit()
                    }
                    KButton {
                        variant: KButton.Primary
                        text: qsTr("Add")
                        working: root.launcher.addingAccount
                        enabled: newAccount.slug.length > 0 && !root.launcher.addingAccount
                        objectName: "launcher.account.add"
                        Accessible.id: objectName
                        onClicked: newAccount.submit()
                    }
                }
                PlainLabel {
                    Layout.fillWidth: true
                    Layout.leftMargin: 40
                    text: newAccount.slug.length === 0 ? qsTr("%1 asks you to sign in the first time.").arg(root.agentLabel)
                        : newAccount.base + "-" + newAccount.slug
                    color: KodosiTheme.inkFaint
                    font.family: newAccount.slug.length === 0 ? Application.font.family : "monospace"
                    font.pixelSize: KodosiTheme.fontFootnote
                    elide: Text.ElideMiddle
                }
                PlainLabel {
                    Layout.fillWidth: true
                    Layout.leftMargin: 40
                    visible: root.launcher.accountError.length > 0
                    text: root.launcher.accountError
                    color: KodosiTheme.caution
                    font.pixelSize: KodosiTheme.fontFootnote
                    wrapMode: Text.WordWrap
                }
            }
        }
    }
    LauncherDropdown {
        id: modesPopover

        parent: modesKey
        onClosed: {
            if (root.menuKind === "modes")
                root.closeMenu()
        }
        contentItem: Column {
            width: 300

            ModeRow {
                visible: root.info !== null && root.info.chat === true
                width: parent.width
                title: qsTr("Opens in")
                options: [{ id: "terminal", label: qsTr("Terminal"), detail: Models.DesktopSettings.opening(root.ownChat, false), caution: false },
                    { id: "chat", label: qsTr("Chat"), detail: Models.DesktopSettings.opening(root.ownChat, true), caution: false }]
                current: root.chat ? "chat" : "terminal"
                objectName: "launcher.view"
                Accessible.id: objectName
                onPicked: id => root.pick("chat", id)
            }
            Rectangle {
                visible: root.info !== null && root.info.chat === true
                width: parent.width
                height: 1
                color: KodosiTheme.alpha(KodosiTheme.hairline, 0.6)
            }
            ModeRow {
                width: parent.width
                title: qsTr("Permissions")
                options: root.permissionOptions()
                current: root.permissions
                objectName: "launcher.permissions"
                Accessible.id: objectName
                onPicked: id => root.pick("permissions", id)
            }
            Rectangle {
                visible: root.outputs.length > 0
                width: parent.width
                height: 1
                color: KodosiTheme.alpha(KodosiTheme.hairline, 0.6)
            }
            ModeRow {
                visible: root.outputs.length > 0
                width: parent.width
                title: qsTr("Verbosity")
                options: root.outputOptions()
                current: root.output
                objectName: "launcher.output"
                Accessible.id: objectName
                onPicked: id => root.pick("output", id)
            }
        }
    }
    LauncherDropdown {
        id: modelPopover

        parent: modelKey
        onOpened: modelList.reset()
        onClosed: {
            if (root.menuKind === "model")
                root.closeMenu()
        }
        contentItem: Column {
            width: 310

            PickerList {
                id: modelList
                rows: AgentOptions.modelRows(root.modelSet, root.modelId, root.loadingModels, root.agentLabel)
                listWidth: 310
                objectName: "launcher.list.model"
                Accessible.id: objectName
                onPicked: id => root.pick("model", id)
                onClosed: root.closeMenu()
            }
            Rectangle {
                visible: root.efforts.length > 0
                width: parent.width
                height: 1
                color: KodosiTheme.alpha(KodosiTheme.hairline, 0.6)
            }
            EffortMeter {
                visible: root.efforts.length > 0
                width: parent.width
                options: root.effortLevels()
                current: root.effortId
                objectName: "launcher.effort"
                Accessible.id: objectName
                onPicked: effort => root.pick("effort", effort)
            }
            Rectangle {
                visible: root.contexts.length > 0
                width: parent.width
                height: 1
                color: KodosiTheme.alpha(KodosiTheme.hairline, 0.6)
            }
            ContextMeter {
                visible: root.contexts.length > 0
                width: parent.width
                options: root.contexts
                current: root.contextId
                objectName: "launcher.context"
                Accessible.id: objectName
                onPicked: context => root.pick("context", context)
            }
            Rectangle {
                visible: root.hasFast
                width: parent.width
                height: 1
                color: KodosiTheme.alpha(KodosiTheme.hairline, 0.6)
            }
            Item {
                visible: root.hasFast
                width: parent.width
                implicitHeight: Math.max(48, fastWords.implicitHeight + 20)

                RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 14
                    anchors.rightMargin: 14
                    spacing: 10

                    KIcon {
                        Layout.preferredWidth: KodosiTheme.scaled(13)
                        Layout.preferredHeight: KodosiTheme.scaled(13)
                        name: "bolt"
                        solid: true
                        color: root.fast ? KodosiTheme.accent : KodosiTheme.inkFaint
                    }
                    ColumnLayout {
                        id: fastWords

                        Layout.fillWidth: true
                        spacing: 2

                        PlainLabel {
                            Layout.fillWidth: true
                            text: qsTr("Fast mode")
                            font.weight: Font.Medium
                            elide: Text.ElideRight
                        }
                        PlainLabel {
                            Layout.fillWidth: true
                            text: qsTr("Answers faster and costs more.")
                            color: KodosiTheme.inkMuted
                            font.pixelSize: KodosiTheme.fontFootnote
                            wrapMode: Text.WordWrap
                        }
                    }
                    KSwitch {
                        checked: root.fast
                        objectName: "launcher.fast"
                        Accessible.id: objectName
                        Accessible.name: qsTr("Fast mode")
                        Accessible.description: qsTr("Answers faster and costs more.")
                        onToggled: {
                            const wanted = checked
                            checked = Qt.binding(() => root.fast)
                            root.launcher.choose("fast", root.info.agent, wanted)
                        }
                    }
                }
            }
        }
    }
    ViewQuestion {
        id: viewQuestion

        agent: root.agentId
        ownChat: root.ownChat
        chat: root.chat
        onChosen: (chat, always) => {
            if (root.ready)
                root.launch(root.launcher.answerView(root.agentId, chat, always))
        }
        onRejected: promptInput.forceActiveFocus()
    }
}
