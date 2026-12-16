pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import QtQuick.Templates as T
import Kodosi.Models 1.0 as Models

Item {
    id: root

    readonly property bool collapsed: !Models.DesktopState.sidebarOpen
    readonly property bool dosi: Models.DesktopState.dosiOpen && !collapsed
    readonly property var pins: Models.DesktopState.pinnedSessionIds
    readonly property var groups: {
        const all = Models.Sessions.folderGroups
        const section = new Set(Models.DesktopState.unreadSection)
        const unreads = section.size > 0 ? Models.Sessions.listedSessions.filter(session => section.has(session.id)) : []
        const pinned = []
        for (const id of pins) {
            if (section.has(id))
                continue
            for (const group of all) {
                const session = (group.sessions || []).find(entry => entry.id === id)
                if (session) {
                    pinned.push(session)
                    break
                }
            }
        }
        const rest = all.map(group => Object.assign({}, group, {
            sessions: (group.sessions || []).filter(entry => !section.has(entry.id) && pins.indexOf(entry.id) < 0)
        }))
            .filter(group => group.sessions.length > 0)
        let previous = null
        for (const group of rest) {
            group.computerStart = group.computer !== previous
            previous = group.computer
        }
        if (pinned.length > 0)
            rest.unshift({ key: "pinned", name: qsTr("Pinned"), pinned: true, folder: true, sessions: pinned })
        if (unreads.length > 0)
            rest.unshift({ key: "unreads", unreads: true, sessions: unreads })
        return rest
    }
    readonly property bool titled: groups.some(group => !group.unreads && !group.pinned && group.computer !== "local")
    readonly property int firstRegular: groups[0]?.unreads ? 1 : 0
    readonly property var projects: Models.Projects.projects
    readonly property var invitations: Models.Projects.invitations
    readonly property bool accountReady: Models.Account.signedIn && Models.Devices.localDeviceEnrolled
    readonly property bool projectsFoldable: projects.length > 0 || invitations.length > 0
    readonly property bool projectsFolded: projectsFoldable && Models.DesktopState.projectsCollapsed
    readonly property bool projectsUnread: projectsFolded && (invitations.length > 0 || Models.Projects.unreadProjects.length > 0)
    readonly property var projectsWaitingSession: projectsFolded && !projectsUnread
        ? Models.Sessions.sessions.find(session => !!session.projectId && session.status !== "closing" && session.asks === true) || null
        : null
    readonly property var approvalSign: ({ sign: "hand", asks: true, signLabel: qsTr("Needs your approval") })
    readonly property var projectWork: {
        if (projectsFolded)
            return ({})
        const work = {}
        for (const session of Models.Sessions.sessions) {
            if (!session.projectId)
                continue
            const project = work[session.projectId] || (work[session.projectId] = { asks: false, working: false })
            project.asks = project.asks || session.asks === true
            project.working = project.working || session.working === true
        }
        return work
    }
    readonly property string selection: {
        switch (Models.DesktopState.activeView) {
        case Models.DesktopState.Sessions: return Models.DesktopState.selectedSessionId.length > 0 ? "terminal:" + Models.DesktopState.selectedSessionId : ""
        case Models.DesktopState.Projects: return Models.Projects.selectedProjectId.length > 0 ? "project:" + Models.Projects.selectedProjectId : ""
        case Models.DesktopState.People: return "people"
        default: return "settings"
        }
    }
    property bool titleBar: false
    property bool notesOffered: false
    property string renamingId: ""
    property Item pillTarget: null
    property var collapsedFolders: ({})
    property var collapsedComputers: ({})
    readonly property var listed: root.groups.reduce((all, group) => all.concat(group.sessions || []), [])

    function landed(sessions: var, landing: var): var {
        const lifted = sessions.find(session => session.id === landing.sessionId)
        if (!lifted)
            return sessions
        const arranged = sessions.filter(session => session !== lifted)
        arranged.splice(Math.min(landing.place, arranged.length), 0, lifted)
        return arranged
    }
    function computerSessions(computer: string): var {
        return root.groups.filter(group => !group.pinned && group.computer === computer)
            .reduce((all, group) => all.concat(group.sessions || []), [])
    }
    function computerFolderKeys(computer: string): var {
        return root.groups.filter(group => !group.pinned && group.folder === true && group.computer === computer)
            .map(group => group.key)
    }
    function moveFolder(computer: string, draggedKey: string, targetKey: string, after: bool): void {
        const keys = root.computerFolderKeys(computer)
        if (keys.length < 2 || draggedKey === targetKey || keys.indexOf(draggedKey) < 0 || keys.indexOf(targetKey) < 0)
            return
        const next = keys.filter(key => key !== draggedKey)
        const targetIndex = next.indexOf(targetKey)
        next.splice(after ? targetIndex + 1 : targetIndex, 0, draggedKey)
        if (next.join("\n") !== keys.join("\n"))
            Models.DesktopState.arrangeFolders(next)
    }
    function toggled(folds: var, key: string): var {
        const next = Object.assign({}, folds)
        next[key] = next[key] !== true
        return next
    }

    signal newTerminalRequested
    signal detailsRequested(string sessionId)
    signal shareRequested(string sessionId)
    signal resumeRequested
    signal paletteRequested
    signal newProjectRequested
    signal dosiSettingsRequested
    signal accountSettingsRequested
    signal aboutRequested
    signal notesRequested
    signal machinesRequested(string computer)

    function signIn(): void {
        Models.DesktopState.activeView = Models.DesktopState.Settings
        if (!Models.Account.signedIn)
            Models.Account.login()
    }
    function openProject(id: string): void {
        Models.DesktopState.activeView = Models.DesktopState.Projects
        Models.Projects.open(id)
    }
    function openTerminal(id: string): void {
        Models.SessionActions.activate(id)
    }
    function syncPill(): void {
        if (!pillTarget || collapsed) {
            pill.visible = false
            return
        }
        const origin = pillTarget.mapToItem(content, 0, 0)
        pill.x = content.x + origin.x
        pill.y = content.y + origin.y
        pill.width = pillTarget.width
        pill.height = pillTarget.height
        pill.visible = true
    }
    function claimPill(item: Item, selected: bool): void {
        if (selected)
            pillTarget = item
        else if (pillTarget === item)
            pillTarget = null
    }

    objectName: "sidebar"
    Accessible.id: objectName
    Accessible.name: qsTr("Projects and sessions")
    Accessible.role: Accessible.Pane
    implicitWidth: Models.DesktopState.sidebarWidth

    Component.onCompleted: Fold.stage = root
    onPillTargetChanged: Qt.callLater(syncPill)
    onGroupsChanged: Qt.callLater(syncPill)
    onProjectsChanged: Qt.callLater(syncPill)
    onProjectsFoldedChanged: Qt.callLater(syncPill)
    onInvitationsChanged: Qt.callLater(syncPill)
    onCollapsedChanged: Qt.callLater(syncPill)

    component SectionHeader: Item {
        id: header

        property string title: ""
        property string addName: ""
        property string identifier: ""
        property bool interactive: true
        property bool foldable: false
        property bool folded: false
        property var projects: []
        property bool unread: false
        property var waitingSession: null

        signal clicked
        signal addClicked

        width: parent ? parent.width : 0
        height: 28

        AbstractButton {
            id: titleButton
            anchors.left: parent.left
            anchors.right: add.visible ? add.left : parent.right
            anchors.rightMargin: 4
            height: parent.height
            enabled: header.interactive
            activeFocusOnTab: header.interactive
            hoverEnabled: header.interactive
            Accessible.name: header.title
            Accessible.description: header.foldable ? (header.folded ? qsTr("Collapsed") : qsTr("Expanded")) : ""
            objectName: header.identifier
            Accessible.id: objectName
            contentItem: RowLayout {
                spacing: 6
                PlainLabel {
                    Layout.leftMargin: 8
                    text: header.title
                    color: titleButton.enabled && titleButton.hovered ? KodosiTheme.ink : KodosiTheme.inkMuted
                    font.pixelSize: KodosiTheme.fontFootnote
                    font.weight: Font.DemiBold
                    verticalAlignment: Text.AlignVCenter
                }
                FoldTriangle {
                    visible: header.foldable
                    folded: header.folded
                }
                Item { Layout.fillWidth: true }
                FoldMarks {
                    visible: header.folded
                    projects: header.projects
                    unread: header.unread
                    waitingSession: header.waitingSession
                }
            }
            onClicked: header.clicked()

            KFocusIndicator { active: titleButton.visualFocus }
        }
        KIconButton {
            id: add
            anchors.right: parent.right
            anchors.rightMargin: 2
            anchors.verticalCenter: parent.verticalCenter
            size: 22
            glyph: "add"
            visible: header.addName.length > 0
            objectName: header.identifier + ".add"
            Accessible.id: objectName
            Accessible.name: header.addName
            ToolTip.visible: hovered
            ToolTip.text: header.addName
            ToolTip.delay: Tip.delay
            onClicked: header.addClicked()
        }
    }

    component FoldTriangle: KIcon {
        id: fold

        property bool folded: false

        implicitWidth: KodosiTheme.scaled(8)
        implicitHeight: KodosiTheme.scaled(8)
        name: "disclosure"
        color: KodosiTheme.inkFaint
        rotation: fold.folded ? 0 : 90

        Behavior on rotation { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
    }

    component FoldMarks: RowLayout {
        id: marks

        property var sessions: []
        property var projects: []
        property bool unread: false
        property var waitingSession: null
        readonly property var list: sessions || []
        readonly property var keys: projects || []
        readonly property int count: list.length + keys.length
        readonly property var urgentSession: waitingSession || list.find(entry => entry.asks) || null
        readonly property var unseenSession: urgentSession ? null : (list.find(entry => Models.Sessions.unseen.indexOf(entry.id) >= 0) || null)

        spacing: 5

        Row {
            spacing: -4

            Repeater {
                model: Math.min(marks.list.length, 3)

                Rectangle {
                    required property int index
                    readonly property var session: marks.list[index] || ({})
                    readonly property bool connected: session.connectionState === "local" || session.connectionState === "connected"
                    readonly property bool awake: connected && Models.DesktopState.stagedSessionIds.indexOf(session.id || "") >= 0
                    readonly property color tint: Identity.accountTint(Models.DesktopSettings.agentOf(session.program || ""),
                        session.programAccount !== undefined ? session.programAccount : -1)

                    width: 13
                    height: 13
                    radius: 4
                    color: awake ? tint : KodosiTheme.mix(KodosiTheme.raised, tint, 0.25)
                    border.width: 1.5
                    border.color: KodosiTheme.ground
                }
            }
            Repeater {
                model: Math.min(marks.keys.length, 3)

                Item {
                    id: projectMark

                    required property int index

                    width: 13
                    height: 13

                    ProjectSigil {
                        key: marks.keys[projectMark.index] || ""
                        size: 13
                    }
                    Rectangle {
                        anchors.fill: parent
                        radius: 4
                        color: "transparent"
                        border.width: 1.5
                        border.color: KodosiTheme.ground
                    }
                }
            }
        }
        RollingText {
            visible: marks.count > 3
            text: "+" + String(marks.count - 3)
            color: KodosiTheme.inkFaint
            font.pixelSize: KodosiTheme.fontCaption
        }
        NewDot {
            visible: marks.unread
        }
        StatusSign {
            size: 10
            session: marks.unread ? null : (marks.urgentSession || marks.unseenSession)
            unseen: marks.urgentSession === null && marks.unseenSession !== null
        }
    }

    component RailItem: AbstractButton {
        id: item

        property bool selected: false

        anchors.horizontalCenter: parent ? parent.horizontalCenter : undefined
        width: 40
        height: 40
        hoverEnabled: true
        scale: pressed ? 0.95 : 1
        Accessible.selected: selected
        ToolTip.visible: hovered
        ToolTip.text: Accessible.name
        ToolTip.delay: Tip.delay

        background: Item {
            Raised { anchors.fill: parent; radius: KodosiTheme.radiusLg; visible: item.selected }
            Rectangle {
                anchors.fill: parent
                radius: KodosiTheme.radiusLg
                color: KodosiTheme.alpha(KodosiTheme.ink, !item.selected && (item.hovered || item.visualFocus) ? 0.06 : 0)
            }
        }
    }

    component UnreadMenuItem: KMenuItem {
        id: unreadItem

        property bool unread: false

        text: unreadItem.unread ? qsTr("Mark as read") : qsTr("Mark as unread")
        iconName: unreadItem.unread ? "answered" : "app-badge"
    }

    ColumnLayout {
        id: rail
        anchors.fill: parent
        visible: root.collapsed
        spacing: 10

        Column {
            Layout.alignment: Qt.AlignHCenter
            Layout.topMargin: root.titleBar ? (KodosiTheme.titleBarHeight - 28) / 2 + 3 : 10
            spacing: 10

            KIconButton {
                anchors.horizontalCenter: parent.horizontalCenter
                glyph: "sidebar"
                objectName: "sidebar.toggle"
                Accessible.id: objectName
                Accessible.name: qsTr("Show sidebar")
                onClicked: Models.DesktopState.sidebarOpen = true
            }
            AbstractButton {
                id: railNew
                anchors.horizontalCenter: parent.horizontalCenter
                width: 34
                height: 34
                hoverEnabled: true
                scale: pressed ? 0.95 : 1
                objectName: "rail.newTerminal"
                Accessible.id: objectName
                Accessible.name: qsTr("New")
                ToolTip.visible: hovered
                ToolTip.text: Models.Shortcuts.hints.newTerminal ? qsTr("New (%1)").arg(Models.Shortcuts.hints.newTerminal) : qsTr("New")
                ToolTip.delay: Tip.delay
                background: Bezel {
                    radius: KodosiTheme.radiusMd
                    fill: railNew.hovered ? KodosiTheme.accentHover : KodosiTheme.accent
                    pressed: railNew.pressed
                    opacity: railNewSpot.hidden ? 0 : 1

                    FoldSpot {
                        id: railNewSpot
                        anchors.fill: parent
                        key: "new"
                        place: "rail"
                        fill: KodosiTheme.accent
                        radius: KodosiTheme.radiusMd
                    }
                }
                contentItem: Item {
                    KIcon { anchors.centerIn: parent; width: 14; height: 14; name: "add"; color: KodosiTheme.accentInk; opacity: railNewSpot.hidden ? 0 : 1 }
                }
                onClicked: root.newTerminalRequested()
            }
        }
        Flickable {
            id: railFlick
            Layout.fillWidth: true
            Layout.fillHeight: true
            contentHeight: railColumn.implicitHeight + 12
            clip: true
            boundsBehavior: Flickable.StopAtBounds

            Column {
                id: railColumn
                y: 6
                width: parent.width
                spacing: 6

                Repeater {
                    model: root.projects.length

                    RailItem {
                        id: railProject

                        required property int index
                        readonly property var entry: root.projects[index] || ({})

                        selected: root.selection === "project:" + entry.id
                        Accessible.name: entry.name || ""
                        contentItem: Item {
                            ProjectSigil {
                                id: railSigil
                                anchors.centerIn: parent
                                key: railProject.entry.id || ""
                                size: 26
                                opacity: railProjectSpot.hidden ? 0 : 1

                                FoldSpot {
                                    id: railProjectSpot
                                    anchors.fill: parent
                                    key: "project:" + (railProject.entry.id || "")
                                    place: "rail"
                                    sigil: railProject.entry.id || ""
                                    view: railFlick
                                }
                            }
                            NewDot {
                                x: railSigil.x + railSigil.width - width / 2 - 1
                                y: railSigil.y - height / 2 + 1
                                visible: Models.Projects.unreadProjects.indexOf(railProject.entry.id) >= 0
                                ring: KodosiTheme.ground
                            }
                        }
                        onClicked: root.openProject(entry.id)
                    }
                }
                Rectangle {
                    anchors.horizontalCenter: parent.horizontalCenter
                    width: 18
                    height: 1
                    radius: 0.5
                    color: KodosiTheme.alpha(KodosiTheme.hairline, 0.7)
                    visible: root.projects.length > 0 && root.listed.length > 0
                }
                Repeater {
                    model: root.listed.length

                    RailItem {
                        id: mark

                        required property int index
                        readonly property var session: root.listed[index] || ({})
                        readonly property bool connected: session.connectionState === "local" || session.connectionState === "connected"

                        selected: root.selection === "terminal:" + session.id
                        Accessible.name: session.name || ""
                        contentItem: Item {
                            AgentMark {
                                anchors.centerIn: parent
                                program: mark.session.program || ""
                                size: 26
                                asleep: !mark.connected || Models.DesktopState.stagedSessionIds.indexOf(mark.session.id) < 0
                                session: mark.session
                                opacity: railMarkSpot.hidden ? 0 : 1

                                FoldSpot {
                                    id: railMarkSpot
                                    anchors.fill: parent
                                    key: "terminal:" + (mark.session.id || "")
                                    place: "rail"
                                    session: mark.session
                                    asleep: !mark.connected || Models.DesktopState.stagedSessionIds.indexOf(mark.session.id) < 0
                                    view: railFlick
                                }
                            }
                            StatusSign {
                                anchors.right: parent.right
                                anchors.top: parent.top
                                session: mark.session
                                unseen: Models.Sessions.unseen.indexOf(mark.session.id) >= 0
                                size: 9
                                backing: KodosiTheme.ground
                            }
                        }
                        onClicked: root.openTerminal(session.id)
                    }
                }
            }
        }
        DosiIsland {
            Layout.alignment: Qt.AlignHCenter
            visible: Models.DesktopState.dosiOn
            onSettingsRequested: root.dosiSettingsRequested()
        }
        Column {
            Layout.alignment: Qt.AlignHCenter
            Layout.bottomMargin: 12
            spacing: 6

            RailItem {
                objectName: root.accountReady ? "sidebar.account" : "sidebar.signIn"
                Accessible.id: objectName
                Accessible.name: root.accountReady ? Identity.selfName : signInLabel.text
                contentItem: Item {
                    PersonAvatar {
                        anchors.centerIn: parent
                        visible: root.accountReady
                        name: Identity.selfName
                        size: 26
                        isSelf: true
                    }
                    SlotMark {
                        anchors.centerIn: parent
                        visible: !Models.Account.signedIn
                        glyph: "person.fill"
                        tint: KodosiTheme.inkMuted
                        size: 26
                    }
                    KIcon {
                        anchors.centerIn: parent
                        width: 16
                        height: 16
                        visible: Models.Account.signedIn && !root.accountReady
                        name: "lock"
                        color: KodosiTheme.inkMuted
                    }
                    StatusSign {
                        anchors.right: parent.right
                        anchors.top: parent.top
                        session: Models.Account.signedIn && (!root.accountReady || Models.Devices.requests.length > 0)
                            ? root.approvalSign : null
                        size: 9
                        backing: KodosiTheme.ground
                    }
                }
                onClicked: root.accountReady ? root.accountSettingsRequested() : root.signIn()
            }
            SidebarMenu {
                anchors.horizontalCenter: parent.horizontalCenter
                opensRight: true
                selected: root.selection === "people" || root.selection === "settings"
                notesOffered: root.notesOffered
                onAboutRequested: root.aboutRequested()
                onNotesRequested: root.notesRequested()
                onMachinesRequested: root.machinesRequested("")
                onResumeRequested: root.resumeRequested()
                onStartRequested: root.newTerminalRequested()
            }
        }
    }

    ColumnLayout {
        anchors.fill: parent
        visible: !root.collapsed
        spacing: 0

        RowLayout {
            Layout.fillWidth: true
            Layout.preferredHeight: root.titleBar ? KodosiTheme.titleBarHeight : -1
            Layout.leftMargin: root.dosi ? 10 : 16
            Layout.rightMargin: 8
            Layout.topMargin: root.titleBar ? 3 : 14
            spacing: 2

            AbstractButton {
                id: back

                Layout.preferredHeight: 26
                Layout.rightMargin: 6
                visible: root.dosi
                implicitWidth: implicitContentWidth + leftPadding + rightPadding
                leftPadding: 7
                rightPadding: 10
                hoverEnabled: true
                activeFocusOnTab: true
                scale: pressed ? 0.95 : 1
                objectName: "dosi.close"
                Accessible.id: objectName
                Accessible.name: qsTr("Back to sessions and projects")
                ToolTip.visible: hovered
                ToolTip.text: Accessible.name
                ToolTip.delay: Tip.delay
                onClicked: Models.DesktopState.dosiOpen = false

                Behavior on scale { NumberAnimation { duration: KodosiTheme.motionHover; easing.type: Easing.OutCubic } }

                background: Bezel {
                    radius: KodosiTheme.radiusSm
                    quiet: true
                    pressed: back.pressed
                    fill: KodosiTheme.buttonFace(back.hovered)
                }
                contentItem: Row {
                    spacing: 3

                    KIcon {
                        anchors.verticalCenter: parent.verticalCenter
                        width: 12
                        height: 12
                        name: "chevron-left"
                        color: KodosiTheme.ink
                    }
                    PlainLabel {
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTr("Back")
                        color: KodosiTheme.ink
                        font.pixelSize: KodosiTheme.fontFootnote
                        font.weight: Font.DemiBold
                    }
                }

                KFocusIndicator { active: back.visualFocus }
            }
            Wordmark {
                size: 16
            }
            Item { Layout.fillWidth: true }
            KIconButton {
                id: dosiCanvas

                readonly property bool shown: Models.DesktopState.dosiCanvasShown
                readonly property bool news: !shown && Models.Canvas.revision >= 0 && Models.Canvas.hasNews(Models.Dosi.canvas.id || "")

                visible: root.dosi && !!Models.Dosi.canvas.id
                glyph: "canvas"
                active: shown
                objectName: "dosi.canvas"
                Accessible.id: objectName
                Accessible.name: shown ? qsTr("Hide canvas") : qsTr("Canvas")
                Accessible.description: news ? qsTr("Something new") : ""
                onClicked: {
                    if (!shown)
                        Models.Canvas.open(Models.Dosi.canvas.id)
                    Models.DesktopState.dosiCanvasShown = !shown
                }

                BreathingDot {
                    x: parent.width - 7
                    y: 1
                    size: 6
                    color: KodosiTheme.look.glowOrange
                    visible: dosiCanvas.news
                }
            }
            DosiNewChat {
                visible: root.dosi && !Models.Dosi.empty
            }
            KIconButton {
                glyph: "search"
                objectName: "sidebar.palette"
                Accessible.id: objectName
                Accessible.name: qsTr("Go to…")
                ToolTip.visible: hovered
                ToolTip.text: Models.Shortcuts.hints.goTo ? qsTr("Go to… (%1)").arg(Models.Shortcuts.hints.goTo) : qsTr("Go to…")
                ToolTip.delay: Tip.delay
                onClicked: root.paletteRequested()
            }
            KIconButton {
                glyph: "sidebar"
                objectName: "sidebar.toggle"
                Accessible.id: objectName
                Accessible.name: qsTr("Hide sidebar")
                onClicked: Models.DesktopState.sidebarOpen = false
            }
        }
        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 12
            Layout.rightMargin: 12
            Layout.topMargin: root.titleBar ? 10 : 14
            Layout.bottomMargin: 6
            spacing: 8
            visible: !root.dosi

            Item {
                Layout.fillWidth: true
                implicitHeight: 34

                Bezel {
                    anchors.fill: parent
                    fill: newTerminal.hovered ? KodosiTheme.accentHover : KodosiTheme.accent
                    pressed: newTerminal.pressed
                    opacity: newSpot.hidden ? 0 : 1

                    FoldSpot {
                        id: newSpot
                        anchors.fill: parent
                        key: "new"
                        place: "row"
                        fill: KodosiTheme.accent
                        radius: KodosiTheme.radiusMd
                    }
                }
                AbstractButton {
                    id: newTerminal
                    anchors.fill: parent
                    objectName: "sidebar.sessions.new"
                    Accessible.id: objectName
                    Accessible.name: qsTr("New")
                    activeFocusOnTab: true
                    hoverEnabled: true
                    scale: pressed ? 0.98 : 1
                    contentItem: RowLayout {
                        id: newTerminalRow
                        spacing: 7
                        opacity: newSpot.hidden ? 0 : 1
                        KIcon { Layout.leftMargin: 12; Layout.preferredWidth: KodosiTheme.scaled(13); Layout.preferredHeight: KodosiTheme.scaled(13); name: "add"; color: KodosiTheme.accentInk }
                        PlainLabel { id: newTerminalTitle; Layout.fillWidth: true; text: qsTr("New"); color: KodosiTheme.accentInk; font.weight: Font.DemiBold; elide: Text.ElideRight }
                        PlainLabel {
                            Layout.rightMargin: 10
                            visible: 12 + KodosiTheme.scaled(13) + 2 * newTerminalRow.spacing + newTerminalTitle.implicitWidth + implicitWidth + 10 <= newTerminalRow.width
                            text: Models.Shortcuts.hints.newTerminal
                            color: KodosiTheme.alpha(KodosiTheme.accentInk, 0.6)
                            font.pixelSize: KodosiTheme.fontCaption
                            opacity: newTerminal.hovered ? 1 : 0

                            Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionHover } }
                        }
                    }
                    onClicked: root.newTerminalRequested()

                    KFocusIndicator {
                        active: newTerminal.visualFocus
                        color: KodosiTheme.accentInk
                    }
                }
            }
            SegmentedPill {
                symbolic: true
                radius: KodosiTheme.radiusMd
                identifier: "sidebar.layout"
                currentValue: Models.DesktopState.stageLayoutMode === Models.DesktopState.Focus ? "single" : "grid"
                options: [
                    { value: "single", icon: "single", label: qsTr("Single view") },
                    { value: "grid", icon: "grid", label: qsTr("Grid view") }
                ]
                onActivated: value => {
                    Models.DesktopState.activeView = Models.DesktopState.Sessions
                    Models.DesktopState.setStageLayoutMode(value === "single" ? Models.DesktopState.Focus : Models.DesktopState.Grid)
                }
            }
        }
        DosiPanel {
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: root.dosi
            onSettingsRequested: root.dosiSettingsRequested()
        }
        Flickable {
            id: flick
            Layout.fillWidth: true
            Layout.fillHeight: true
            contentHeight: content.implicitHeight + 16
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            ScrollBar.vertical: KScrollBar {}
            visible: !root.dosi

            SelectionPill {
                id: pill
                visible: false
                radius: KodosiTheme.radiusMd
                fill: KodosiTheme.raised

                Behavior on y { NumberAnimation { duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot } }
                Behavior on height { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
            }
            Column {
                id: content
                x: 8
                y: 8
                width: flick.width - 16
                spacing: 2

                onImplicitHeightChanged: Qt.callLater(root.syncPill)
                onWidthChanged: Qt.callLater(root.syncPill)

                SectionHeader {
                    title: qsTr("Projects")
                    addName: qsTr("New project")
                    identifier: "sidebar.projects"
                    interactive: root.projectsFoldable
                    foldable: root.projectsFoldable
                    folded: root.projectsFolded
                    projects: root.projects.map(entry => entry.id)
                    unread: root.projectsUnread
                    waitingSession: root.projectsWaitingSession
                    onClicked: Models.DesktopState.projectsCollapsed = !Models.DesktopState.projectsCollapsed
                    onAddClicked: root.accountReady ? root.newProjectRequested() : root.signIn()

                    Repeater {
                        model: root.projectsFolded ? root.projects.length : 0

                        FoldSpot {
                            required property int index
                            readonly property var entry: root.projects[index] || ({})

                            x: 10
                            y: 3
                            width: 22
                            height: 22
                            key: "project:" + (entry.id || "")
                            place: "row"
                            sigil: entry.id || ""
                            tucked: true
                        }
                    }
                }
                Repeater {
                    model: root.projectsFolded ? 0 : root.invitations.length

                    Item {
                        id: invitation

                        required property int index
                        readonly property var entry: root.invitations[index] || ({})

                        width: content.width
                        height: invitationColumn.implicitHeight + 24

                        Rectangle {
                            anchors.fill: parent
                            anchors.topMargin: 2
                            anchors.bottomMargin: 2
                            radius: KodosiTheme.radiusLg
                            color: KodosiTheme.alpha(KodosiTheme.accentSoft, 0.55)
                            border.width: 1
                            border.color: KodosiTheme.alpha(KodosiTheme.accent, 0.45)
                        }
                        ColumnLayout {
                            id: invitationColumn
                            x: 10
                            y: 12
                            width: parent.width - 20
                            spacing: 8

                            RowLayout {
                                spacing: 9
                                ProjectSigil { key: invitation.entry.projectId || ""; size: 22 }
                                ColumnLayout {
                                    Layout.fillWidth: true
                                    spacing: 1

                                    PlainLabel {
                                        Layout.fillWidth: true
                                        text: invitation.entry.projectName || ""
                                        font.weight: Font.DemiBold
                                        elide: Text.ElideRight
                                    }
                                    PlainLabel {
                                        Layout.fillWidth: true
                                        visible: !!invitation.entry.inviterName
                                        text: qsTr("%1 invited you").arg(invitation.entry.inviterName || "")
                                        color: KodosiTheme.inkMuted
                                        font.pixelSize: KodosiTheme.fontCaption
                                        elide: Text.ElideRight
                                    }
                                }
                            }
                            RowLayout {
                                spacing: 6
                                KButton {
                                    compact: true
                                    variant: KButton.Primary
                                    text: qsTr("Join")
                                    objectName: "sidebar.invitation.accept." + invitation.entry.id
                                    Accessible.id: objectName
                                    onClicked: Models.Projects.acceptInvitation(invitation.entry.id)
                                }
                                KButton {
                                    compact: true
                                    variant: KButton.Ghost
                                    text: qsTr("Not now")
                                    objectName: "sidebar.invitation.decline." + invitation.entry.id
                                    Accessible.id: objectName
                                    onClicked: Models.Projects.declineInvitation(invitation.entry.id)
                                }
                            }
                        }
                    }
                }
                Repeater {
                    model: root.projectsFolded ? 0 : root.projects.length

                    AbstractButton {
                        id: project

                        required property int index
                        readonly property var entry: root.projects[index] || ({})
                        readonly property bool selected: root.selection === "project:" + entry.id
                        readonly property bool unread: Models.Projects.unreadProjects.indexOf(entry.id) >= 0
                        readonly property var work: root.projectWork[entry.id] || ({ asks: false, working: false })

                        width: parent ? parent.width : 0
                        height: 34
                        hoverEnabled: true
                        activeFocusOnTab: true
                        objectName: "sidebar.project." + entry.id
                        Accessible.id: objectName
                        Accessible.name: entry.name || ""
                        Accessible.description: unread ? qsTr("New messages") : ""
                        Accessible.selected: selected

                        onSelectedChanged: root.claimPill(project, selected)
                        Component.onCompleted: root.claimPill(project, selected)
                        Component.onDestruction: root.claimPill(project, false)

                        contentItem: RowLayout {
                            spacing: 9

                            ProjectSigil {
                                Layout.leftMargin: 8
                                key: project.entry.id || ""
                                size: 22
                                opacity: projectSpot.hidden ? 0 : 1

                                FoldSpot {
                                    id: projectSpot
                                    anchors.fill: parent
                                    key: "project:" + (project.entry.id || "")
                                    place: "row"
                                    sigil: project.entry.id || ""
                                    view: flick
                                }
                            }
                            PlainLabel {
                                Layout.fillWidth: true
                                text: project.entry.name || ""
                                color: project.selected || project.hovered || project.unread ? KodosiTheme.ink : KodosiTheme.inkMuted
                                font.weight: project.selected || project.unread ? Font.DemiBold : Font.Medium
                                elide: Text.ElideRight
                            }
                            NewDot {
                                Layout.rightMargin: 12
                                visible: project.unread
                            }
                            StatusSign {
                                Layout.rightMargin: 8
                                visible: !project.unread && project.work.asks
                                session: ({ sign: "hand", asks: true, signLabel: qsTr("Needs your approval") })
                            }
                            BreathingDot {
                                Layout.rightMargin: 13
                                visible: !project.unread && !project.work.asks && project.work.working
                                size: 6
                                color: KodosiTheme.glowOrange
                            }
                        }
                        background: Rectangle {
                            radius: KodosiTheme.radiusMd
                            color: KodosiTheme.alpha(KodosiTheme.ink, !project.selected && (project.hovered || project.visualFocus) ? 0.06 : 0)
                        }

                        onClicked: root.openProject(entry.id)
                        T.ContextMenu.onRequested: position => {
                            projectMenu.projectId = project.entry.id || ""
                            projectMenu.popupFor(project, position)
                        }

                        SessionDropArea {
                            anchors.fill: parent
                            objectName: project.objectName + ".drop"
                            onSessionDropped: id => Models.SessionActions.dropOnProject(id, project.entry.id)
                        }
                    }
                }
                PlainLabel {
                    width: parent.width
                    leftPadding: 10
                    visible: !root.projectsFolded && Models.Projects.catalogTruncated
                    text: qsTr("More projects exist. Use Go to… to find them.")
                    color: KodosiTheme.inkFaint
                    font.pixelSize: KodosiTheme.fontCaption
                    wrapMode: Text.WordWrap
                }
                Item { width: 1; height: 14 }
                Repeater {
                    model: Math.max(1, root.groups.length)

                    Item {
                        id: folder

                        required property int index
                        readonly property var group: root.groups[index] || ({})
                        readonly property bool unreads: group.unreads === true
                        readonly property bool folded: group.folder === true && root.collapsedFolders[group.key] === true
                        readonly property bool computerFolded: root.titled && !unreads && !group.pinned && root.collapsedComputers[group.computer] === true
                        readonly property bool firstComputer: index === root.firstRegular

                        width: content.width
                        height: folderColumn.implicitHeight
                        onYChanged: Qt.callLater(root.syncPill)

                        Column {
                            id: folderColumn
                            width: parent.width
                            spacing: 2

                        Item { width: 1; height: 14; visible: folder.firstComputer && folder.index > 0 }
                        Loader {
                            width: parent.width
                            active: folder.unreads || (folder.firstComputer && !root.titled)
                            visible: active
                            sourceComponent: SectionHeader {
                                title: folder.unreads ? qsTr("Unreads") : qsTr("Sessions")
                                identifier: folder.unreads ? "sidebar.unreads" : "sidebar.terminals"
                                interactive: !folder.unreads
                                onClicked: Models.DesktopState.activeView = Models.DesktopState.Sessions
                            }
                        }
                        AbstractButton {
                            id: computerHeader

                            readonly property var sessions: folder.computerFolded ? root.computerSessions(folder.group.computer) : []
                            readonly property var machine: {
                                if (!visible || folder.group.owner)
                                    return null
                                return Models.Devices.machines.find(entry => folder.group.computer === "local"
                                    ? entry.own : !entry.own && entry.deviceId === folder.group.computerId) || null
                            }
                            readonly property bool showActions: machine !== null
                                && (computerHover.hovered || visualFocus || machineSettings.visualFocus || wakeMachine.visualFocus)

                            width: parent.width
                            height: folder.firstComputer ? 26 : 42
                            padding: 0
                            visible: root.titled && folder.group.computerStart === true && !folder.group.pinned
                            hoverEnabled: true
                            objectName: "sidebar.computer." + (folder.group.computer || "")
                            Accessible.id: objectName
                            Accessible.name: folder.group.computerOffline === true
                                ? qsTr("%1 is offline").arg(folder.group.computerTitle || "") : folder.group.computerTitle || ""
                            Accessible.description: folder.computerFolded ? qsTr("Collapsed") : qsTr("Expanded")
                            onClicked: root.collapsedComputers = root.toggled(root.collapsedComputers, folder.group.computer)
                            T.ContextMenu.onRequested: position => {
                                if (!computerHeader.machine)
                                    return
                                machineMenu.computer = computerHeader.machine.deviceId
                                machineMenu.popupFor(computerHeader, position)
                            }

                            contentItem: Item {}
                            HoverHandler { id: computerHover }
                            RowLayout {
                                anchors.left: parent.left
                                anchors.leftMargin: 8
                                anchors.right: parent.right
                                anchors.rightMargin: 4
                                anchors.bottom: parent.bottom
                                height: 26
                                spacing: 6

                                PersonAvatar {
                                    visible: !!folder.group.owner
                                    name: folder.group.owner || ""
                                    key: folder.group.ownerUserId || ""
                                    size: 14
                                }
                                KIcon {
                                    visible: !folder.group.owner
                                    Layout.preferredWidth: KodosiTheme.scaled(13)
                                    Layout.preferredHeight: KodosiTheme.scaled(13)
                                    name: Models.Devices.computerIcons[folder.group.computerId || ""] || "machines"
                                    color: KodosiTheme.inkFaint
                                }
                                PlainLabel {
                                    Layout.fillWidth: true
                                    Layout.maximumWidth: Math.ceil(implicitWidth)
                                    text: folder.group.computerTitle || ""
                                    color: computerHeader.hovered ? KodosiTheme.ink : KodosiTheme.inkMuted
                                    font.pixelSize: KodosiTheme.fontFootnote
                                    font.weight: Font.DemiBold
                                    elide: Text.ElideRight
                                }
                                KIcon {
                                    visible: folder.group.computerOffline === true
                                    Layout.preferredWidth: KodosiTheme.scaled(10)
                                    Layout.preferredHeight: KodosiTheme.scaled(10)
                                    name: "offline"
                                    color: KodosiTheme.inkFaint
                                }
                                FoldTriangle {
                                    folded: folder.computerFolded
                                }
                                Item { Layout.fillWidth: true }
                                FoldMarks {
                                    visible: folder.computerFolded && !computerHeader.showActions
                                    sessions: computerHeader.sessions
                                }
                                Row {
                                    visible: computerHeader.showActions
                                    spacing: 2

                                    KIconButton {
                                        id: wakeMachine

                                        readonly property var power: computerHeader.machine && computerHeader.machine.power || ({})
                                        size: 22
                                        glyph: "alarm"
                                        visible: power.away === "asleep" && power.canWake === true && Models.Devices.localDeviceEnrolled
                                        objectName: computerHeader.objectName + ".wake"
                                        Accessible.id: objectName
                                        Accessible.name: qsTranslate("MachinesSheet", "Wake")
                                        onClicked: Models.Devices.wake(computerHeader.machine.deviceId)
                                    }
                                    KIconButton {
                                        id: machineSettings

                                        size: 22
                                        glyph: "settings"
                                        objectName: computerHeader.objectName + ".settings"
                                        Accessible.id: objectName
                                        Accessible.name: qsTr("Machine settings")
                                        onClicked: root.machinesRequested(computerHeader.machine.deviceId)
                                    }
                                }
                            }
                            KFocusIndicator { active: computerHeader.visualFocus }
                        }
                        Item {
                            width: 1
                            height: 6
                            visible: folder.group.folder === true && !folder.computerFolded && !folder.group.pinned && !(root.titled && folder.group.computerStart === true) && !folder.firstComputer
                        }
                        AbstractButton {
                            id: folderHeader
                            width: parent.width
                            height: 24
                            visible: folder.group.folder === true && !folder.computerFolded
                            hoverEnabled: true
                            objectName: "sidebar.folder." + folder.group.key
                            Accessible.id: objectName
                            Accessible.name: folder.group.host ? qsTr("%1 on %2").arg(folderLabel.text, folder.group.host) : folderLabel.text
                            contentItem: RowLayout {
                                spacing: 6
                                KIcon {
                                    Layout.leftMargin: 8
                                    Layout.preferredWidth: KodosiTheme.scaled(12)
                                    Layout.preferredHeight: KodosiTheme.scaled(12)
                                    name: folder.group.pinned ? "pin" : "folder"
                                    solid: true
                                    color: KodosiTheme.inkFaint
                                }
                                PlainLabel {
                                    id: folderLabel
                                    Layout.fillWidth: true
                                    Layout.maximumWidth: Math.ceil(implicitWidth)
                                    Layout.minimumWidth: Math.min(implicitWidth, 40)
                                    text: folder.group.name || ""
                                    color: folderHeader.hovered ? KodosiTheme.inkMuted : KodosiTheme.inkFaint
                                    font.pixelSize: KodosiTheme.fontCaption
                                    font.weight: Font.Medium
                                    elide: Text.ElideRight
                                }
                                FoldTriangle {
                                    folded: folder.folded
                                }
                                Item { Layout.fillWidth: true }
                                FoldMarks {
                                    visible: folder.folded
                                    Layout.rightMargin: 2
                                    sessions: folder.group.sessions || []
                                }
                                KIconButton {
                                    id: branchButton
                                    size: 20
                                    glyph: "branch"
                                    visible: folder.group.repository === true
                                        && (folderHover.hovered || (branchPopover.visible && branchPopover.directory === folder.group.directory))
                                    open: branchPopover.visible && branchPopover.directory === folder.group.directory
                                    objectName: "sidebar.folder.branch." + folder.group.key
                                    Accessible.id: objectName
                                    Accessible.name: qsTr("New session on a new branch in %1").arg(folder.group.name)
                                    ToolTip.visible: hovered && !branchPopover.visible
                                    ToolTip.text: qsTr("New session on a new branch")
                                    ToolTip.delay: Tip.delay
                                    onClicked: branchPopover.openAt(branchButton, folder.group.directory)
                                }
                                KIconButton {
                                    readonly property string agent: folder.group.likeAgent || ""

                                    Layout.rightMargin: 2
                                    size: 20
                                    glyph: "add"
                                    visible: folder.group.canStart === true && folderHover.hovered
                                    objectName: "sidebar.folder.new." + folder.group.key
                                    Accessible.id: objectName
                                    Accessible.name: agent.length > 0
                                        ? qsTr("New %1 in %2").arg(Models.DesktopSettings.agentLabel(agent), folder.group.name)
                                        : qsTr("New session in %1").arg(folder.group.name)
                                    onClicked: Models.SessionActions.createInFolder(folder.group.key)
                                }
                                KIconButton {
                                    Layout.rightMargin: 2
                                    size: 20
                                    glyph: "close"
                                    destructive: true
                                    visible: folder.group.offline === true && folderHover.hovered
                                    objectName: "sidebar.folder.close." + folder.group.key
                                    Accessible.id: objectName
                                    Accessible.name: qsTr("Close sessions")
                                    onClicked: closeDialog.askOffline((folder.group.sessions || []).map(session => session.id), folder.group.host || "")
                                }
                            }
                            HoverHandler { id: folderHover }
                            Item {
                                anchors.fill: parent
                                z: -1
                                Drag.dragType: Drag.Automatic
                                Drag.supportedActions: Qt.MoveAction
                                Drag.mimeData: ({
                                    "application/x-kodosi-sidebar-folder": folder.group.key || "",
                                    "application/x-kodosi-sidebar-folder-computer": folder.group.computer || ""
                                })
                                Drag.active: folderDrag.active

                                DragHandler {
                                    id: folderDrag
                                    enabled: folder.group.folder === true && !folder.group.pinned
                                        && root.computerFolderKeys(folder.group.computer || "").length > 1
                                    target: null
                                }
                            }
                            KFocusIndicator { active: folderHeader.visualFocus }
                            onClicked: root.collapsedFolders = root.toggled(root.collapsedFolders, folder.group.key)
                        }
                        DropArea {
                            id: rows

                            property var moving: null
                            property bool settling: false
                            readonly property bool shuffling: moving !== null || settling
                            readonly property var sessions: folder.group.sessions || []
                            readonly property var shown: moving ? root.landed(sessions, moving) : sessions

                            function place(y: real): int {
                                return Math.max(0, Math.min(Math.floor(y / (rows.height + rowColumn.spacing) * rows.sessions.length), rows.sessions.length - 1))
                            }
                            function dragged(drag: var): string {
                                if (folder.unreads)
                                    return ""
                                const sessionId = drag.getDataAsString("application/x-kodosi-sidebar-session")
                                return rows.sessions.length > 1 && rows.sessions.some(session => session.id === sessionId) ? sessionId : ""
                            }
                            function settle(): void {
                                rows.settling = true
                                rows.moving = null
                                Qt.callLater(() => {
                                    rows.settling = false
                                })
                            }

                            width: parent.width
                            height: rowColumn.height
                            visible: rowRepeater.count > 0
                            keys: ["application/x-kodosi-sidebar-session"]
                            onYChanged: Qt.callLater(root.syncPill)
                            onEntered: drag => {
                                const sessionId = rows.dragged(drag)
                                drag.accepted = sessionId.length > 0
                                if (drag.accepted)
                                    rows.moving = { sessionId, place: rows.place(drag.y) }
                            }
                            onPositionChanged: drag => {
                                const place = rows.place(drag.y)
                                if (rows.moving && rows.moving.place !== place)
                                    rows.moving = { sessionId: rows.moving.sessionId, place }
                            }
                            onExited: rows.settle()
                            onDropped: drop => {
                                const sessionId = rows.dragged(drop)
                                const ids = sessionId.length > 0
                                    ? root.landed(rows.sessions, { sessionId, place: rows.place(drop.y) }).map(session => session.id)
                                    : []
                                if (ids.length > 0)
                                    drop.accept(Qt.MoveAction)
                                if (ids.length > 0 && ids.join() !== rows.sessions.map(session => session.id).join()) {
                                    const focused = Array.from({ length: rowRepeater.count }, (_, at) => rowRepeater.itemAt(at)).find(row => row && row.activeFocus)?.sessionId
                                    if (folder.group.pinned)
                                        Models.DesktopState.arrangePins(ids)
                                    else
                                        Models.SessionActions.arrange(ids)
                                    if (focused)
                                        Qt.callLater(() => rowRepeater.itemAt(rows.shown.findIndex(session => session.id === focused))?.forceActiveFocus())
                                }
                                rows.settle()
                            }

                            Column {
                                id: rowColumn

                                width: parent.width
                                spacing: 2

                                Repeater {
                                    id: rowRepeater

                                    model: folder.folded || folder.computerFolded ? 0 : rows.sessions.length

                                    AbstractButton {
                                        id: row

                                        required property int index
                                        readonly property var session: rows.shown[index] || ({})
                                        readonly property bool sharedBy: (folder.unreads || folder.group.pinned === true) && session.isOwner === false && !!session.ownerName
                                        readonly property string sessionId: session.id || ""
                                        readonly property bool selected: root.selection === "terminal:" + sessionId
                                        readonly property bool lifted: rows.moving !== null && rows.moving.sessionId === sessionId
                                        readonly property bool holdsPill: selected && !lifted
                                        readonly property bool staged: Models.DesktopState.stagedSessionIds.indexOf(sessionId) >= 0
                                        readonly property bool unseen: Models.Sessions.unseen.indexOf(sessionId) >= 0
                                        readonly property bool renaming: root.renamingId === sessionId && sessionId.length > 0
                                        readonly property var viewers: (session.connectedUsers || []).filter(user => user !== Models.Account.userId)
                                        readonly property bool unreachable: session.kind === "remote" && !Models.Account.online && session.connectionState !== "blocked"
                                        readonly property bool stale: unreachable && session.connectionState !== "connected"
                                        readonly property string detail: session.kind === "remote" && session.status === "offline"
                                            ? (unreachable ? qsTr("Offline") : qsTr("%1 is offline").arg(session.hostLabel || qsTr("Remote computer")))
                                            : stale ? qsTr("Offline")
                                            : session.activity || (session.kind === "remote" && session.connectionState !== "connected" ? session.message || "" : "")
                                        readonly property bool connected: session.connectionState === "local" || session.connectionState === "connected"
                                        readonly property string summary: stale ? "" : Models.Appearance.leadingSummary(session, Models.Appearance.summaryFirst)
                                        readonly property bool troubled: session.connectionState === "blocked" || session.status === "offline"
                                            || (session.connectionState === "offline" && !!session.message)
                                        readonly property bool signed: sign.form.length > 0

                                        width: parent ? parent.width : 0
                                        height: 38
                                        hoverEnabled: true
                                        activeFocusOnTab: true
                                        objectName: "sidebar.session." + sessionId
                                        Accessible.id: objectName
                                        Accessible.name: session.name || ""
                                        Accessible.selected: selected

                                        onHoldsPillChanged: root.claimPill(row, holdsPill)
                                        Component.onCompleted: root.claimPill(row, holdsPill)
                                        Component.onDestruction: root.claimPill(row, false)
                                        onYChanged: Qt.callLater(root.syncPill)
                                        onHeightChanged: Qt.callLater(root.syncPill)

                                        contentItem: RowLayout {
                                            spacing: 9
                                            opacity: row.lifted ? 0.5 : 1

                                            AgentMark {
                                                Layout.leftMargin: 8
                                                program: row.session.program || ""
                                                size: 22
                                                asleep: !row.staged || !row.connected
                                                session: row.session
                                                instant: rows.shuffling
                                                opacity: rowSpot.hidden ? 0 : 1

                                                ShareBadge {
                                                    anchors.right: parent.right
                                                    anchors.bottom: parent.bottom
                                                    anchors.rightMargin: -4
                                                    anchors.bottomMargin: -4
                                                    visible: !!row.session.projectId
                                                        || (row.session.isOwner !== false && (row.session.sharedWith || []).length > 0)
                                                    project: row.session.projectId || ""
                                                    ring: row.selected ? KodosiTheme.raised : KodosiTheme.ground
                                                }
                                                FoldSpot {
                                                    id: rowSpot
                                                    anchors.fill: parent
                                                    key: "terminal:" + row.sessionId
                                                    place: "row"
                                                    session: row.session
                                                    asleep: !row.staged || !row.connected
                                                    view: flick
                                                }
                                            }
                                            ColumnLayout {
                                                Layout.fillWidth: true
                                                spacing: 1
                                                visible: !row.renaming

                                                PlainLabel {
                                                    Layout.fillWidth: true
                                                    text: row.summary || row.session.name || ""
                                                    color: row.selected || row.staged ? KodosiTheme.ink : KodosiTheme.inkMuted
                                                    font.weight: row.selected ? Font.DemiBold : Font.Medium
                                                    elide: Text.ElideRight
                                                }
                                                Item {
                                                    id: caption

                                                    readonly property bool shown: place.shown || activity.shown

                                                    Layout.fillWidth: true
                                                    implicitHeight: Math.max(place.implicitHeight, activity.implicitHeight)
                                                    visible: shown

                                                    SessionPlace {
                                                        id: place
                                                        width: Math.min(implicitWidth, activity.shown ? caption.width * 0.6 : caption.width)
                                                        height: caption.height
                                                        session: row.session
                                                        color: KodosiTheme.inkFaint
                                                    }
                                                    PlainLabel {
                                                        id: dot
                                                        x: place.width + 4
                                                        anchors.verticalCenter: parent.verticalCenter
                                                        visible: place.shown && activity.shown
                                                        text: "\u00b7"
                                                        color: KodosiTheme.inkFaint
                                                        font.pixelSize: KodosiTheme.fontCaption
                                                    }
                                                    ActivityLine {
                                                        id: activity
                                                        x: place.shown ? dot.x + dot.implicitWidth + 4 : 0
                                                        width: Math.max(0, caption.width - x)
                                                        height: caption.height
                                                        session: row.session
                                                        words: row.summary.length > 0 ? row.session.name || "" : row.detail
                                                        color: KodosiTheme.inkFaint
                                                        pixelSize: KodosiTheme.fontCaption
                                                        instant: rows.shuffling
                                                    }
                                                }
                                            }
                                            KTextField {
                                                Layout.fillWidth: true
                                                Layout.preferredHeight: 26
                                                visible: row.renaming
                                                topPadding: 3
                                                bottomPadding: 3
                                                leftPadding: 8
                                                objectName: row.objectName + ".name"
                                                Accessible.id: objectName
                                                Accessible.name: qsTr("Session name")
                                                onVisibleChanged: {
                                                    if (visible) {
                                                        text = row.session.name || ""
                                                        forceActiveFocus()
                                                        selectAll()
                                                    }
                                                }
                                                onAccepted: {
                                                    Models.SessionActions.rename(row.sessionId, text)
                                                    root.renamingId = ""
                                                }
                                                onActiveFocusChanged: {
                                                    if (!activeFocus && row.renaming)
                                                        root.renamingId = ""
                                                }
                                                Keys.onEscapePressed: root.renamingId = ""
                                            }
                                            AvatarStack {
                                                visible: row.viewers.length > 0 && !actions.visible && !row.renaming
                                                userIds: row.viewers
                                                size: 15
                                                limit: 2
                                                ring: row.selected ? KodosiTheme.raised : KodosiTheme.ground
                                            }
                                            HelperMarks {
                                                session: row.session
                                                visible: working && !actions.visible
                                                instant: rows.shuffling
                                            }
                                            StatusSign {
                                                id: sign
                                                session: row.session
                                                unseen: row.unseen
                                                instant: rows.shuffling
                                                visible: form.length > 0 && !actions.visible
                                            }
                                            Rectangle {
                                                Layout.rightMargin: 4
                                                implicitWidth: 6
                                                implicitHeight: 6
                                                radius: 3
                                                color: KodosiTheme.caution
                                                visible: !row.signed && row.troubled && !actions.visible
                                            }
                                            PersonAvatar {
                                                visible: row.sharedBy && !actions.visible && !row.renaming
                                                name: row.session.ownerName || ""
                                                key: row.session.ownerUserId || ""
                                                size: 15
                                                Accessible.name: qsTr("Shared by %1").arg(row.session.ownerName || "")
                                            }
                                            Row {
                                                id: actions
                                                visible: (rowHover.hovered || row.visualFocus) && !row.renaming
                                                spacing: 0

                                                KIconButton {
                                                    size: 24
                                                    glyph: "minimize"
                                                    visible: row.staged
                                                    objectName: row.objectName + ".minimize"
                                                    Accessible.id: objectName
                                                    Accessible.name: qsTr("Minimize")
                                                    onClicked: Models.SessionActions.minimize(row.sessionId)
                                                }
                                                KIconButton {
                                                    size: 24
                                                    glyph: "close"
                                                    destructive: true
                                                    enabled: row.session.canClose === true
                                                    objectName: row.objectName + ".close"
                                                    Accessible.id: objectName
                                                    Accessible.name: qsTr("Close session")
                                                    onClicked: closeDialog.ask(row.sessionId, row.session.name || "")
                                                }
                                            }
                                            Item {
                                                Layout.preferredWidth: 2
                                            }
                                        }
                                        background: Rectangle {
                                            visible: !row.lifted
                                            radius: KodosiTheme.radiusMd
                                            color: KodosiTheme.alpha(KodosiTheme.ink, !row.selected && (rowHover.hovered || row.visualFocus) ? 0.06 : 0)
                                        }

                                        onClicked: root.openTerminal(sessionId)
                                        onDoubleClicked: {
                                            if (row.session.isOwner === true)
                                                root.renamingId = sessionId
                                        }
                                        T.ContextMenu.onRequested: position => {
                                            terminalMenu.sessionId = row.sessionId
                                            terminalMenu.popupFor(row, position)
                                        }

                                        HoverHandler { id: rowHover }
                                        SessionDragSource {
                                            anchors.fill: parent
                                            enabled: !row.renaming
                                            sessionId: row.sessionId
                                            inSidebar: true
                                        }
                                        Loader {
                                            anchors.fill: parent
                                            active: row.lifted
                                            sourceComponent: DropSlot {
                                                shown: true
                                                radius: KodosiTheme.radiusMd
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        }
                        DropArea {
                            id: folderDrop

                            property bool dropAfter: false
                            readonly property bool reorderable: folder.group.folder === true && !folder.group.pinned && !folder.computerFolded

                            function accepts(drag: var): bool {
                                if (!reorderable)
                                    return false
                                const draggedKey = drag.getDataAsString("application/x-kodosi-sidebar-folder")
                                const draggedComputer = drag.getDataAsString("application/x-kodosi-sidebar-folder-computer")
                                return draggedKey.length > 0 && draggedKey !== folder.group.key && draggedComputer === (folder.group.computer || "")
                            }

                            anchors.fill: parent
                            keys: ["application/x-kodosi-sidebar-folder"]
                            onEntered: drag => {
                                drag.accepted = accepts(drag)
                                if (drag.accepted)
                                    dropAfter = drag.y >= height / 2
                            }
                            onPositionChanged: drag => {
                                if (containsDrag)
                                    dropAfter = drag.y >= height / 2
                            }
                            onDropped: drop => {
                                if (!accepts(drop))
                                    return
                                drop.accept(Qt.MoveAction)
                                root.moveFolder(folder.group.computer || "",
                                    drop.getDataAsString("application/x-kodosi-sidebar-folder"),
                                    folder.group.key || "", drop.y >= height / 2)
                            }

                            Rectangle {
                                visible: folderDrop.containsDrag && !folderDrop.dropAfter
                                anchors.top: parent.top
                                anchors.left: parent.left
                                anchors.right: parent.right
                                anchors.leftMargin: 6
                                anchors.rightMargin: 6
                                height: 2
                                radius: 1
                                color: KodosiTheme.accent
                            }
                            Rectangle {
                                visible: folderDrop.containsDrag && folderDrop.dropAfter
                                anchors.bottom: parent.bottom
                                anchors.left: parent.left
                                anchors.right: parent.right
                                anchors.leftMargin: 6
                                anchors.rightMargin: 6
                                height: 2
                                radius: 1
                                color: KodosiTheme.accent
                            }
                        }
                    }
                }
            }
        }
        DosiRow {
            Layout.fillWidth: true
            onSettingsRequested: root.dosiSettingsRequested()
            Layout.leftMargin: 8
            Layout.rightMargin: 8
            Layout.topMargin: 6
            visible: !root.dosi && Models.DesktopState.dosiOn
        }
        Column {
            Layout.fillWidth: true
            Layout.leftMargin: root.accountReady ? 7 : 12
            Layout.rightMargin: 12
            Layout.topMargin: 8
            Layout.bottomMargin: KodosiTheme.frameInset
            spacing: 2
            visible: !root.dosi

            RowLayout {
                width: parent.width
                spacing: root.accountReady ? 4 : 8

                AbstractButton {
                    id: signInButton

                    readonly property bool approving: Models.Account.signedIn

                    Layout.fillWidth: true
                    implicitHeight: 34
                    visible: !root.accountReady
                    activeFocusOnTab: true
                    hoverEnabled: true
                    scale: pressed ? 0.97 : 1
                    objectName: "sidebar.signIn"
                    Accessible.id: objectName
                    Accessible.name: signInLabel.text

                    Behavior on scale { NumberAnimation { duration: KodosiTheme.motionHover; easing.type: Easing.OutCubic } }

                    background: Bezel {
                        quiet: true
                        pressed: signInButton.pressed
                        fill: KodosiTheme.buttonFace(signInButton.hovered)
                    }
                    contentItem: RowLayout {
                        spacing: 9

                        SlotMark {
                            Layout.leftMargin: 8
                            visible: !signInButton.approving
                            glyph: "person.fill"
                            tint: KodosiTheme.inkMuted
                            size: 20
                        }
                        ShimmerText {
                            id: signInLabel

                            Layout.fillWidth: true
                            Layout.leftMargin: signInButton.approving ? 12 : 0
                            text: signInButton.approving ? qsTr("Approve this device")
                                : Models.Account.signingIn || Models.Account.restoring.length > 0 ? qsTr("Signing in…") : qsTr("Sign in")
                            active: Models.Account.signingIn || Models.Account.restoring.length > 0
                            color: KodosiTheme.ink
                            font.pixelSize: KodosiTheme.fontBody
                            font.weight: Font.DemiBold
                            elide: Text.ElideRight
                        }
                        StatusSign {
                            Layout.rightMargin: 8
                            session: signInButton.approving ? root.approvalSign : null
                        }
                    }
                    onClicked: root.signIn()

                    KFocusIndicator { active: signInButton.visualFocus }
                }
                AbstractButton {
                    id: account

                    implicitWidth: 34
                    implicitHeight: 34
                    visible: root.accountReady
                    hoverEnabled: true
                    activeFocusOnTab: true
                    scale: pressed ? 0.95 : 1
                    objectName: "sidebar.account"
                    Accessible.id: objectName
                    Accessible.name: qsTr("Account")
                    ToolTip.visible: hovered
                    ToolTip.text: Identity.selfName
                    ToolTip.delay: Tip.delay

                    Behavior on scale { NumberAnimation { duration: KodosiTheme.motionHover; easing.type: Easing.OutCubic } }

                    contentItem: Item {
                        PersonAvatar { anchors.centerIn: parent; name: Identity.selfName; size: 24; isSelf: true }
                        StatusSign {
                            anchors.right: parent.right
                            anchors.top: parent.top
                            session: Models.Devices.requests.length > 0 ? root.approvalSign : null
                            size: 9
                            backing: KodosiTheme.ground
                        }
                    }
                    background: Rectangle {
                        radius: KodosiTheme.radiusMd
                        color: KodosiTheme.alpha(KodosiTheme.ink, account.hovered ? 0.06 : 0)
                    }
                    onClicked: root.accountSettingsRequested()

                    KFocusIndicator { active: account.visualFocus }
                }
                SidebarMenu {
                    Layout.fillWidth: root.accountReady
                    wide: root.accountReady
                    selected: root.selection === "people" || root.selection === "settings"
                    notesOffered: root.notesOffered
                    onAboutRequested: root.aboutRequested()
                    onNotesRequested: root.notesRequested()
                    onMachinesRequested: root.machinesRequested("")
                    onResumeRequested: root.resumeRequested()
                    onStartRequested: root.newTerminalRequested()
                }
            }
        }
    }

    HoverHandler {
        onHoveredChanged: Fold.pointing = hovered
        onPointChanged: Fold.pointer = point.position
    }
    MouseArea {
        anchors.top: parent.top
        anchors.bottom: parent.bottom
        anchors.right: parent.right
        anchors.rightMargin: -4
        width: 8
        visible: !root.collapsed
        cursorShape: Qt.SizeHorCursor
        preventStealing: true
        Accessible.ignored: true
        onPositionChanged: mouse => {
            if (pressed)
                Models.DesktopState.resizeSidebar(mapToItem(root, mouse.x, 0).x)
        }
    }
    DosiFold {
        anchors.fill: parent
        z: 10
    }
    KMenu {
        id: machineMenu

        property string computer: ""

        KMenuItem { text: qsTr("Machine settings"); iconName: "machines"; onTriggered: root.machinesRequested(machineMenu.computer) }
    }
    KMenu {
        id: projectMenu

        property string projectId: ""

        UnreadMenuItem {
            unread: Models.Projects.unreadProjects.indexOf(projectMenu.projectId) >= 0
            objectName: "sidebar.project.unread"
            onTriggered: Models.Projects.markUnread(projectMenu.projectId, !unread)
        }
    }
    KMenu {
        id: terminalMenu

        property string sessionId: ""
        readonly property var session: Models.Sessions.presentationForSession(sessionId)

        KMenuItem { text: qsTr("Open"); iconName: "terminal"; onTriggered: root.openTerminal(terminalMenu.sessionId) }
        KMenuItem {
            text: root.pins.indexOf(terminalMenu.sessionId) >= 0 ? qsTr("Unpin") : qsTr("Pin")
            iconName: "pin"
            objectName: "sidebar.terminal.pin"
            onTriggered: Models.DesktopState.togglePin(terminalMenu.sessionId)
        }
        UnreadMenuItem {
            unread: Models.Sessions.unseen.indexOf(terminalMenu.sessionId) >= 0
            objectName: "sidebar.terminal.unread"
            onTriggered: Models.SessionActions.markUnread(terminalMenu.sessionId, !unread)
        }
        KMenuItem { text: qsTr("Rename"); iconName: "edit"; enabled: terminalMenu.session.isOwner === true; onTriggered: root.renamingId = terminalMenu.sessionId }
        KMenuItem { text: qsTr("Share…"); iconName: "share"; enabled: terminalMenu.session.isOwner === true; onTriggered: root.shareRequested(terminalMenu.sessionId) }
        KMenuItem { text: qsTr("Details"); iconName: "info"; onTriggered: root.detailsRequested(terminalMenu.sessionId) }
        MenuSeparator { contentItem: Rectangle { implicitHeight: 1; color: KodosiTheme.hairline } }
        KMenuItem { text: qsTr("Minimize"); iconName: "minimize"; enabled: Models.DesktopState.stagedSessionIds.indexOf(terminalMenu.sessionId) >= 0; onTriggered: Models.SessionActions.minimize(terminalMenu.sessionId) }
        KMenuItem { text: qsTr("Close…"); iconName: "close"; destructive: true; enabled: terminalMenu.session.canClose === true; onTriggered: closeDialog.ask(terminalMenu.sessionId, terminalMenu.session.name || "") }
    }
    KPopover {
        id: branchPopover

        property string directory: ""

        function openAt(item: Item, folder: string): void {
            const point = item.mapToItem(root, item.width + 8, -14)
            x = point.x
            y = point.y
            directory = folder
            branchName.clear()
            Models.SessionActions.suggestBranch()
            open()
        }
        function start(): void {
            if (Models.SessionActions.createOnBranch(directory, branchName.text))
                close()
        }

        objectName: "sidebar.branch"
        width: 280
        transformOrigin: Popup.TopLeft
        padding: 16
        focus: true
        onOpened: {
            branchName.selectAll()
            branchName.forceActiveFocus(Qt.PopupFocusReason)
        }
        Connections {
            target: Models.SessionActions

            function onBranchSuggested(branch: string): void {
                if (branchPopover.visible && branchName.length === 0) {
                    branchName.text = branch
                    branchName.selectAll()
                }
            }
        }
        contentItem: ColumnLayout {
            spacing: 10

            RowLayout {
                spacing: 8

                KIcon { Layout.preferredWidth: KodosiTheme.scaled(15); Layout.preferredHeight: KodosiTheme.scaled(15); name: "branch"; color: KodosiTheme.inkMuted }
                PlainLabel { text: qsTr("New branch"); color: KodosiTheme.ink; font.pixelSize: KodosiTheme.fontHeadline; font.weight: Font.DemiBold }
            }
            KTextField {
                id: branchName

                Layout.fillWidth: true
                objectName: "sidebar.branch.name"
                Accessible.id: objectName
                Accessible.name: qsTr("Branch name")
                placeholderText: qsTr("Branch name")
                onAccepted: branchPopover.start()
            }
            PlainLabel {
                Layout.fillWidth: true
                text: qsTr("The branch gets its own folder, and a session starts there.")
                color: KodosiTheme.inkFaint
                font.pixelSize: KodosiTheme.fontCaption
                wrapMode: Text.WordWrap
            }
            KButton {
                Layout.fillWidth: true
                objectName: "sidebar.branch.start"
                Accessible.id: objectName
                variant: KButton.Primary
                enabled: branchName.text.trim().length > 0
                text: qsTr("Start")
                onClicked: branchPopover.start()
            }
        }
    }
    CloseSessionDialog {
        id: closeDialog
    }
}
