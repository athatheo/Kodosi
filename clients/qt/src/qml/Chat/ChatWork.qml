pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Column {
    id: root

    required property var line
    required property Models.SessionChat chat
    required property Look look
    property string findTarget: ""
    readonly property bool open: chat.opened.indexOf(line.id) >= 0
    readonly property bool railOpen: chat.opened.indexOf(line.id + ".rail") >= 0
    readonly property bool thoughtOpen: chat.opened.indexOf(line.id + ".thought") >= 0
    readonly property bool filesOpen: chat.opened.indexOf(line.id + ".files") >= 0
    readonly property var reasoning: line.reasoning || []
    readonly property var changedFiles: line.changedFiles || []
    readonly property var railEntries: line.railEntries || line.steps || []
    readonly property bool hasChips: (line.failedCount || 0) > 0 || reasoning.length > 0 || changedFiles.length > 0 || (line.helpersCount || 0) > 0
    readonly property bool showRail: !hasChips || railOpen

    signal held()
    signal linkActivated(string link)
    signal pictureOpened(string name)

    spacing: 6

    component OutcomeChip: AbstractButton {
        id: chip

        property bool active: false
        property bool caution: false
        property bool dot: false
        property string added: ""
        property string removed: ""

        implicitWidth: chipRow.implicitWidth + 20
        implicitHeight: KodosiTheme.scaled(26)
        hoverEnabled: true
        activeFocusOnTab: true
        background: Raised {
            radius: height / 2
            look: root.look
            fill: chip.active || chip.hovered ? root.look.lifted : root.look.raised

            Rectangle {
                anchors.fill: parent
                radius: parent.radius
                color: "transparent"
                border.width: chip.visualFocus ? 1.5 : 0
                border.color: root.look.accentStrong
            }
        }
        contentItem: Row {
            id: chipRow
            anchors.centerIn: parent
            spacing: 5

            Rectangle {
                visible: chip.dot
                anchors.verticalCenter: parent.verticalCenter
                width: 6
                height: 6
                radius: 3
                color: root.look.caution
            }
            PlainLabel {
                anchors.verticalCenter: parent.verticalCenter
                text: chip.text
                color: chip.caution ? root.look.caution : chip.active ? root.look.ink : root.look.inkMuted
                font.pixelSize: KodosiTheme.fontCaption
            }
            PlainLabel {
                visible: chip.added.length > 0
                anchors.verticalCenter: parent.verticalCenter
                text: chip.added
                color: root.look.ready
                font.family: "monospace"
                font.pixelSize: KodosiTheme.fontCaption
            }
            PlainLabel {
                visible: chip.removed.length > 0
                anchors.verticalCenter: parent.verticalCenter
                text: chip.removed
                color: root.look.danger
                font.family: "monospace"
                font.pixelSize: KodosiTheme.fontCaption
            }
        }
    }

    component ChangedFilesPanel: Column {
        id: panel

        required property var files
        property string targetKey: ""
        property string query: ""
        property string scope: ""
        property string openPath: ""
        onTargetKeyChanged: {
            if (targetKey)
                openPath = targetKey
        }
        Component.onCompleted: {
            if (targetKey)
                openPath = targetKey
        }
        readonly property var dirs: {
            const order = []
            const counts = {}
            for (const f of files || []) {
                const d = f.topDir || ""
                if (!d)
                    continue
                if (!counts[d])
                    order.push(d)
                counts[d] = (counts[d] || 0) + 1
            }
            return order.slice(0, 6).map(d => ({ dir: d, count: counts[d] }))
        }
        readonly property var filtered: {
            const needle = query.trim().toLowerCase()
            return (files || []).filter(f =>
                (!scope || f.topDir === scope) && (!needle || (f.path || "").toLowerCase().includes(needle)))
        }

        width: parent.width
        spacing: 6

        // Single file: show inline diff directly
        Loader {
            active: (panel.files || []).length === 1
            visible: active
            width: panel.width
            sourceComponent: Column {
                id: singleFile
                readonly property var file: panel.files[0]
                width: panel.width
                spacing: 4

                Row {
                    spacing: 6
                    PlainLabel {
                        text: singleFile.file.path || ""
                        color: root.look.inkMuted
                        font.family: "monospace"
                        font.pixelSize: KodosiTheme.fontCaption
                        elide: Text.ElideMiddle
                    }
                    PlainLabel { text: "+" + (singleFile.file.added ?? 0); color: root.look.ready; font.family: "monospace"; font.pixelSize: KodosiTheme.fontCaption }
                    PlainLabel { text: "−" + (singleFile.file.removed ?? 0); color: root.look.danger; font.family: "monospace"; font.pixelSize: KodosiTheme.fontCaption }
                }
                ChangeLines {
                    width: parent.width
                    lines: singleFile.file.lines || []
                    more: singleFile.file.more === true
                    look: root.look
                }
            }
        }

        // Multi-file (2..400+): filter input + directory scope + bounded ListView
        Loader {
            active: (panel.files || []).length > 1
            visible: active
            width: panel.width
            sourceComponent: Item {
                width: panel.width
                implicitHeight: multiCol.implicitHeight

                Rectangle {
                    x: 2
                    width: 1
                    height: multiCol.implicitHeight
                    color: root.look.hairline
                }
                Column {
                    id: multiCol
                    x: 12
                    width: parent.width - 12
                    spacing: 6

                    KTextField {
                        visible: (panel.files || []).length > 8
                        width: parent.width
                        compact: true
                        placeholderText: qsTr("Filter %n files", "", (panel.files || []).length)
                        onTextChanged: panel.query = text
                    }
                    Well {
                        visible: panel.dirs.length > 1
                        width: Math.min(parent.width, scopeRow.implicitWidth + 6)
                        height: scopeRow.implicitHeight + 6
                        radius: height / 2
                        look: root.look

                        Flickable {
                            anchors.fill: parent
                            anchors.margins: 3
                            contentWidth: scopeRow.implicitWidth
                            contentHeight: scopeRow.implicitHeight
                            flickableDirection: Flickable.HorizontalFlick
                            boundsBehavior: Flickable.StopAtBounds
                            clip: true

                            Row {
                                id: scopeRow
                                spacing: 2

                            AbstractButton {
                                id: allScopeBtn
                                implicitWidth: allScopeLbl.implicitWidth + 16
                                implicitHeight: KodosiTheme.scaled(22)
                                hoverEnabled: true
                                onClicked: panel.scope = ""
                                background: Raised {
                                    visible: panel.scope === ""
                                    radius: height / 2
                                    look: root.look
                                    fill: root.look.raised
                                }
                                contentItem: PlainLabel {
                                    id: allScopeLbl
                                    anchors.centerIn: parent
                                    text: qsTr("All %1").arg((panel.files || []).length)
                                    color: panel.scope === "" ? root.look.ink : root.look.inkFaint
                                    font.pixelSize: KodosiTheme.fontCaption
                                }
                            }
                            Repeater {
                                model: panel.dirs
                                AbstractButton {
                                    id: dirScopeBtn
                                    required property var modelData
                                    readonly property bool active: panel.scope === modelData.dir
                                    implicitWidth: dirScopeLbl.implicitWidth + 16
                                    implicitHeight: KodosiTheme.scaled(22)
                                    hoverEnabled: true
                                    onClicked: panel.scope = modelData.dir
                                    background: Raised {
                                        visible: dirScopeBtn.active
                                        radius: height / 2
                                        look: root.look
                                        fill: root.look.raised
                                    }
                                    contentItem: PlainLabel {
                                        id: dirScopeLbl
                                        anchors.centerIn: parent
                                        text: dirScopeBtn.modelData.dir + " (" + dirScopeBtn.modelData.count + ")"
                                        color: dirScopeBtn.active ? root.look.ink : root.look.inkFaint
                                        font.pixelSize: KodosiTheme.fontCaption
                                    }
                                }
                            }
                            }
                        }
                    }
                    ListView {
                        width: parent.width
                        height: Math.min(220, contentHeight)
                        clip: true
                        boundsBehavior: Flickable.StopAtBounds
                        model: panel.filtered
                        ScrollBar.vertical: KScrollBar {}

                        delegate: Column {
                            id: fRow
                            required property var modelData
                            readonly property string key: modelData.id || modelData.path || ""
                            readonly property bool expanded: panel.openPath === key
                            width: ListView.view.width
                            spacing: 4

                            AbstractButton {
                                id: fRowBtn
                                width: parent.width
                                implicitHeight: KodosiTheme.scaled(26)
                                hoverEnabled: true
                                onClicked: {
                                    root.held()
                                    panel.openPath = fRow.expanded ? "" : fRow.key
                                }
                                background: Rectangle {
                                    radius: KodosiTheme.radiusXs
                                    color: fRow.expanded || fRowBtn.hovered ? root.look.raised : "transparent"
                                }
                                contentItem: RowLayout {
                                    spacing: 6
                                    PlainLabel {
                                        Layout.fillWidth: true
                                        text: fRow.modelData.path || ""
                                        color: root.look.ink
                                        font.family: "monospace"
                                        font.pixelSize: KodosiTheme.fontCaption
                                        elide: Text.ElideLeft
                                    }
                                    PlainLabel {
                                        text: "+" + (fRow.modelData.added ?? 0)
                                        color: root.look.ready
                                        font.family: "monospace"
                                        font.pixelSize: KodosiTheme.fontCaption
                                    }
                                    PlainLabel {
                                        text: "−" + (fRow.modelData.removed ?? 0)
                                        color: root.look.danger
                                        font.family: "monospace"
                                        font.pixelSize: KodosiTheme.fontCaption
                                    }
                                }
                            }
                            Loader {
                                active: fRow.expanded && (fRow.modelData.lines || []).length > 0
                                visible: active
                                width: parent.width
                                sourceComponent: ChangeLines {
                                    width: parent.width
                                    lines: fRow.modelData.lines || []
                                    more: fRow.modelData.more === true
                                    look: root.look
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // Stage 0: 1-line-above borderless trail header
    AbstractButton {
        id: header

        width: Math.min(implicitWidth, root.width)
        implicitWidth: headerRow.implicitWidth + 8
        implicitHeight: Math.max(KodosiTheme.scaled(26), headerRow.implicitHeight + 4)
        hoverEnabled: true
        activeFocusOnTab: true
        objectName: "chat.work." + root.line.id
        Accessible.role: Accessible.Button
        Accessible.checkable: true
        Accessible.checked: root.open
        Accessible.name: [root.line.summary || "", (root.line.failedCount || 0) > 0 ? qsTr("%n failed", "", root.line.failedCount) : "", root.line.duration || ""]
            .filter(Boolean).join(", ")
        Accessible.description: root.open ? qsTr("Hide the steps") : qsTr("Show the steps")
        ToolTip.visible: hovered
        ToolTip.text: Accessible.description
        ToolTip.delay: Tip.delay
        onClicked: {
            root.held()
            root.chat.toggle(root.line.id)
        }

        background: Rectangle {
            radius: KodosiTheme.radiusXs
            color: header.hovered ? root.look.raised : "transparent"
            border.width: header.visualFocus ? 1.5 : 0
            border.color: root.look.accentStrong
        }
        contentItem: Row {
            id: headerRow
            anchors.verticalCenter: parent.verticalCenter
            leftPadding: 4
            rightPadding: 4
            spacing: 6

            KIcon {
                anchors.verticalCenter: parent.verticalCenter
                width: KodosiTheme.scaled(10)
                height: KodosiTheme.scaled(10)
                name: "disclosure"
                rotation: root.open ? 90 : 0
                color: root.look.inkFaint
                Behavior on rotation { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
            }
            ChatWorkSign {
                visible: (root.line.indicator || "") === "question"
                anchors.verticalCenter: parent.verticalCenter
                mark: "question"
                glyph: "ask"
                size: 10
                look: root.look
            }
            PlainLabel {
                anchors.verticalCenter: parent.verticalCenter
                text: root.line.summary || ""
                color: (root.line.indicator || "") === "question" ? root.look.accent : root.look.inkFaint
                font.pixelSize: KodosiTheme.fontFootnote
                elide: Text.ElideRight
            }
            Rectangle {
                visible: (root.line.failedCount || 0) > 0
                anchors.verticalCenter: parent.verticalCenter
                width: 6
                height: 6
                radius: 3
                color: root.look.caution
            }
            PlainLabel {
                visible: (root.line.failedCount || 0) > 0
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("%n failed", "", root.line.failedCount || 0)
                color: root.look.caution
                font.pixelSize: KodosiTheme.fontFootnote
            }
            PlainLabel {
                visible: (root.line.duration || "").length > 0
                anchors.verticalCenter: parent.verticalCenter
                text: root.line.duration || ""
                color: root.look.inkFaint
                font.pixelSize: KodosiTheme.fontFootnote
            }
        }
    }

    // Stage 1: Borderless outcome chips + on-demand Thought & Changed-Files explorer
    Column {
        visible: root.open
        width: root.width
        spacing: 8

        Flow {
            visible: root.hasChips
            width: parent.width
            spacing: 5

            OutcomeChip {
                visible: (root.line.failedCount || 0) > 0
                caution: true
                dot: true
                text: qsTr("%n failed", "", root.line.failedCount || 0)
                onClicked: {
                    root.held()
                    root.chat.ensureOpen(root.line.id + ".rail")
                    if (root.line.firstFailed)
                        root.chat.ensureOpen(root.line.firstFailed)
                }
            }
            OutcomeChip {
                visible: root.reasoning.length > 0
                active: root.thoughtOpen
                text: qsTr("Thought")
                onClicked: {
                    root.held()
                    root.chat.toggle(root.line.id + ".thought")
                }
            }
            OutcomeChip {
                visible: root.changedFiles.length > 0
                active: root.filesOpen
                text: root.changedFiles.length === 1
                    ? (root.changedFiles[0].name || "")
                    : qsTr("Changed %n files", "", root.changedFiles.length)
                added: "+" + (root.line.changedAdded ?? 0)
                removed: "−" + (root.line.changedRemoved ?? 0)
                onClicked: {
                    root.held()
                    root.chat.toggle(root.line.id + ".files")
                }
            }
            OutcomeChip {
                visible: (root.line.helpersCount || 0) > 0
                text: qsTr("%n helpers", "", root.line.helpersCount || 0)
                onClicked: {
                    root.held()
                    root.chat.ensureOpen(root.line.id + ".rail")
                    if (root.line.firstHelper)
                        root.chat.ensureOpen(root.line.firstHelper)
                }
            }
            AbstractButton {
                id: railToggleBtn
                visible: root.railEntries.length > 0
                implicitWidth: railBtnRow.implicitWidth + 14
                implicitHeight: KodosiTheme.scaled(26)
                hoverEnabled: true
                activeFocusOnTab: true
                Accessible.role: Accessible.Button
                Accessible.checkable: true
                Accessible.checked: root.railOpen
                onClicked: {
                    root.held()
                    root.chat.toggle(root.line.id + ".rail")
                }
                background: Rectangle {
                    radius: height / 2
                    color: railToggleBtn.hovered || root.railOpen ? root.look.raised : "transparent"
                }
                contentItem: Row {
                    id: railBtnRow
                    anchors.centerIn: parent
                    spacing: 4
                    PlainLabel {
                        anchors.verticalCenter: parent.verticalCenter
                        text: root.railOpen ? qsTr("Hide steps") : qsTr("All %n steps", "", root.line.stepsCount || root.railEntries.length)
                        color: root.look.inkFaint
                        font.pixelSize: KodosiTheme.fontCaption
                    }
                    KIcon {
                        anchors.verticalCenter: parent.verticalCenter
                        width: KodosiTheme.scaled(9)
                        height: KodosiTheme.scaled(9)
                        name: "disclosure"
                        rotation: root.railOpen ? 90 : 0
                        color: root.look.inkFaint
                    }
                }
            }
        }

        // Bounded scrollable Thought panel (160px cap)
        Loader {
            active: root.thoughtOpen && root.reasoning.length > 0
            visible: active
            width: parent.width
            sourceComponent: Well {
                width: parent.width
                height: Math.min(160, thoughtFlick.contentHeight + 18)
                look: root.look

                Flickable {
                    id: thoughtFlick
                    anchors.fill: parent
                    anchors.margins: 9
                    contentWidth: width
                    contentHeight: thoughtWords.implicitHeight
                    clip: true
                    boundsBehavior: Flickable.StopAtBounds
                    ScrollBar.vertical: KScrollBar {}

                    KReadOnlyText {
                        id: thoughtWords
                        width: thoughtFlick.width
                        text: root.reasoning.join("\n\n")
                        color: root.look.inkMuted
                        font.pixelSize: KodosiTheme.fontFootnote
                        selectionColor: root.look.accent
                    }
                }
            }
        }

        // Scalable Changed-Files explorer
        Loader {
            active: root.filesOpen && root.changedFiles.length > 0
            visible: active
            width: parent.width
            sourceComponent: ChangedFilesPanel {
                width: parent.width
                files: root.changedFiles
            }
        }

        // Stage 2: Borderless Noiplex STEP_LINE vertical hairline rail
        Item {
            visible: root.showRail && root.railEntries.length > 0
            width: parent.width
            implicitHeight: railColumn.implicitHeight + 4

            Rectangle {
                x: 10
                y: 14
                width: 1
                height: Math.max(0, railColumn.implicitHeight - 28)
                color: root.look.hairline
            }
            Column {
                id: railColumn
                x: 24
                width: parent.width - 24
                spacing: 2

                Repeater {
                    model: Models.KeyedList { values: root.open && root.showRail ? root.railEntries : [] }

                    Loader {
                        id: entryLoader
                        required property var modelData
                        width: railColumn.width
                        sourceComponent: modelData.kind === "fileBatch" ? batchComponent
                            : modelData.kind === "commentary" ? commentaryComponent : stepComponent

                        Component {
                            id: stepComponent
                            ChatStep {
                                width: entryLoader.width
                                step: entryLoader.modelData
                                chat: root.chat
                                look: root.look
                                onHeld: root.held()
                                onLinkActivated: link => root.linkActivated(link)
                                onPictureOpened: name => root.pictureOpened(name)
                            }
                        }
                        Component {
                            id: commentaryComponent
                            KReadOnlyText {
                                width: entryLoader.width
                                topPadding: 3
                                bottomPadding: 3
                                text: entryLoader.modelData.text || ""
                                color: root.look.inkMuted
                                font.pixelSize: KodosiTheme.fontFootnote
                                selectionColor: root.look.accent
                            }
                        }
                        Component {
                            id: batchComponent
                            Column {
                                id: batchCol
                                readonly property var batch: entryLoader.modelData
                                readonly property bool batchOpen: root.chat.opened.indexOf(batch.id) >= 0
                                width: entryLoader.width
                                spacing: 4

                                AbstractButton {
                                    id: batchBtn
                                    width: parent.width
                                    implicitHeight: KodosiTheme.scaled(28)
                                    hoverEnabled: true
                                    onClicked: {
                                        root.held()
                                        root.chat.toggle(batchCol.batch.id)
                                    }
                                    Item {
                                        x: -24
                                        anchors.verticalCenter: parent.verticalCenter
                                        width: 22
                                        height: 22

                                        Rectangle {
                                            anchors.fill: parent
                                            radius: KodosiTheme.radiusXs + 2
                                            color: root.look.surface
                                        }
                                        Raised {
                                            anchors.fill: parent
                                            anchors.margins: 1
                                            radius: KodosiTheme.radiusXs
                                            look: root.look
                                            fill: root.look.raised
                                        }
                                        KIcon {
                                            anchors.centerIn: parent
                                            width: 10
                                            height: 10
                                            name: "edit"
                                            color: root.look.inkMuted
                                        }
                                    }
                                    background: Rectangle {
                                        radius: KodosiTheme.radiusXs
                                        color: batchBtn.hovered ? root.look.raised : "transparent"
                                    }
                                    contentItem: RowLayout {
                                        spacing: 8
                                        PlainLabel {
                                            Layout.fillWidth: true
                                            text: qsTr("Changed %n files", "", batchCol.batch.count || 0)
                                            color: root.look.ink
                                            font.pixelSize: KodosiTheme.fontFootnote
                                        }
                                        PlainLabel { text: "+" + (batchCol.batch.added ?? 0); color: root.look.ready; font.family: "monospace"; font.pixelSize: KodosiTheme.fontCaption }
                                        PlainLabel { text: "−" + (batchCol.batch.removed ?? 0); color: root.look.danger; font.family: "monospace"; font.pixelSize: KodosiTheme.fontCaption }
                                        KIcon {
                                            Layout.preferredWidth: KodosiTheme.scaled(10)
                                            Layout.preferredHeight: Layout.preferredWidth
                                            name: "disclosure"
                                            rotation: batchCol.batchOpen ? 90 : 0
                                            color: root.look.inkFaint
                                        }
                                    }
                                }
                                Loader {
                                    active: batchCol.batchOpen
                                    visible: active
                                    width: parent.width
                                    sourceComponent: ChangedFilesPanel {
                                        width: parent.width
                                        files: batchCol.batch.files || []
                                        targetKey: {
                                            const prefix = (batchCol.batch.id || "") + ":"
                                            return root.findTarget.startsWith(prefix) ? root.findTarget.slice(prefix.length) : ""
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
}
