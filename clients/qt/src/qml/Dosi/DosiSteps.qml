pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Column {
    id: root

    property var row: ({})
    property string revealTarget: ""
    property bool open: false
    property bool railOpen: false
    property bool thoughtOpen: false
    property bool memoryOpen: false
    property bool decisionsOpen: false
    property bool filesOpen: false
    property string attention: ""

    readonly property var steps: row.steps || []
    readonly property var marks: row.marks || []
    readonly property var touched: row.touched || []
    readonly property var thoughts: row.thoughts || []
    readonly property var memories: row.memories || []
    readonly property var decisions: row.decisions || []
    readonly property var changedFiles: row.changedFiles || []
    readonly property int stepCount: row.stepCount || 0
    readonly property int decisionCount: row.decisionCount || 0
    readonly property int failedCount: row.failedCount || 0
    readonly property bool running: row.running === true
    readonly property string duration: row.duration || ""
    readonly property bool hasChips: failedCount > 0 || thoughts.length > 0 || touched.length > 0 || memories.length > 0 || decisions.length > 0 || changedFiles.length > 0
    readonly property bool showRail: !hasChips || railOpen

    signal held

    function reveal(tool: var): void {
        if (tool.onCanvas)
            Models.Dosi.showSection(tool.targetKind, tool.targetValue, root.row.computer || "")
        else if (tool.targetKind === "url")
            Models.DesktopFiles.openWebUrl(tool.targetValue)
        else
            Models.Dosi.open(tool.targetKind, tool.targetValue)
    }

    function headerSummary(): string {
        if (running && (row.summary || "").length > 0)
            return row.summary
        if (stepCount === 0 && decisionCount === 0 && thoughts.length > 0)
            return qsTranslate("ChatWork", "Thought")
        if (stepCount === 0 && decisionCount > 0)
            return qsTranslate("kodosi::SessionChat", "%n decisions", "", decisionCount)
        const s = qsTranslate("kodosi::SessionChat", "%n steps", "", stepCount)
        return decisionCount > 0 ? s + ", " + qsTranslate("kodosi::SessionChat", "%n decisions", "", decisionCount) : s
    }

    function applyReveal(): void {
        if (!revealTarget)
            return
        open = true
        if (revealTarget === "thought") {
            thoughtOpen = true
            return
        }
        const matched = steps.find(step => step.id === revealTarget)
        if (!matched)
            return
        if (matched.itemKind === "question")
            decisionsOpen = true
        else
            railOpen = true
    }

    spacing: 6
    onRevealTargetChanged: applyReveal()
    Component.onCompleted: applyReveal()

    component TrailChip: AbstractButton {
        id: chip

        property bool active: false
        property bool caution: false
        property bool dot: false
        property string iconName: ""
        property bool readyIcon: false
        property string label: ""

        implicitWidth: chipRow.implicitWidth + 20
        implicitHeight: KodosiTheme.scaled(26)
        hoverEnabled: true
        activeFocusOnTab: true

        background: Raised {
            radius: height / 2
            fill: chip.active ? KodosiTheme.lifted : KodosiTheme.raised

            Rectangle {
                anchors.fill: parent
                anchors.margins: -1.5
                radius: height / 2
                color: "transparent"
                border.width: chip.visualFocus ? 1.5 : 0
                border.color: KodosiTheme.accentStrong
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
                color: KodosiTheme.caution
            }
            KIcon {
                visible: chip.iconName.length > 0
                anchors.verticalCenter: parent.verticalCenter
                width: KodosiTheme.scaled(10)
                height: KodosiTheme.scaled(10)
                name: chip.iconName
                color: chip.readyIcon ? KodosiTheme.ready : KodosiTheme.inkMuted
            }
            PlainLabel {
                anchors.verticalCenter: parent.verticalCenter
                text: chip.label
                color: chip.caution ? KodosiTheme.caution : chip.active ? KodosiTheme.ink : KodosiTheme.inkMuted
                font.pixelSize: KodosiTheme.fontCaption
            }
        }
    }

    // Stage 0: Quiet 1-line-above header with stacked touched session/project sigils
    AbstractButton {
        id: header

        width: Math.min(implicitWidth, root.width)
        implicitWidth: headerRow.implicitWidth + 8
        implicitHeight: Math.max(KodosiTheme.scaled(26), headerRow.implicitHeight + 4)
        hoverEnabled: true
        activeFocusOnTab: true
        Accessible.role: Accessible.Button
        Accessible.checkable: true
        Accessible.checked: root.open
        Accessible.name: root.headerSummary()
        ToolTip.visible: hovered
        ToolTip.text: root.open ? qsTr("Hide the steps") : qsTr("Show the steps")
        ToolTip.delay: Tip.delay
        onClicked: {
            root.held()
            root.open = !root.open
        }

        background: Rectangle {
            radius: KodosiTheme.radiusXs
            color: header.hovered ? KodosiTheme.raised : "transparent"
            border.width: header.visualFocus ? 1.5 : 0
            border.color: KodosiTheme.accentStrong
        }
        contentItem: Row {
            id: headerRow
            x: 2
            spacing: 6

            KIcon {
                anchors.verticalCenter: parent.verticalCenter
                width: KodosiTheme.scaled(9)
                height: KodosiTheme.scaled(9)
                name: "disclosure"
                rotation: root.open ? 90 : 0
                color: KodosiTheme.inkFaint

                Behavior on rotation { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
            }
            Row {
                visible: root.marks.length > 0
                anchors.verticalCenter: parent.verticalCenter
                spacing: -4

                Repeater {
                    model: root.marks

                    Item {
                        id: mark

                        required property var modelData
                        required property int index

                        z: -index
                        width: mini.implicitWidth
                        height: 14

                        DosiMini {
                            id: mini
                            tool: mark.modelData
                        }
                        Rectangle {
                            anchors.fill: parent
                            anchors.margins: -1.5
                            radius: 5.5
                            color: "transparent"
                            border.width: 1.5
                            border.color: KodosiTheme.ground
                        }
                    }
                }
            }
            Spinner {
                visible: root.running
                anchors.verticalCenter: parent.verticalCenter
                size: 10
            }
            PlainLabel {
                anchors.verticalCenter: parent.verticalCenter
                text: root.headerSummary()
                color: root.running ? KodosiTheme.ink : KodosiTheme.inkMuted
                font.pixelSize: KodosiTheme.fontFootnote
                elide: Text.ElideRight
            }
            Row {
                visible: root.failedCount > 0
                anchors.verticalCenter: parent.verticalCenter
                spacing: 4

                Rectangle {
                    anchors.verticalCenter: parent.verticalCenter
                    width: 6
                    height: 6
                    radius: 3
                    color: KodosiTheme.caution
                }
                PlainLabel {
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("ChatWork", "%n failed", "", root.failedCount)
                    color: KodosiTheme.caution
                    font.pixelSize: KodosiTheme.fontFootnote
                }
            }
            PlainLabel {
                visible: !root.running && root.duration.length > 0
                anchors.verticalCenter: parent.verticalCenter
                text: root.duration
                color: KodosiTheme.inkFaint
                font.pixelSize: KodosiTheme.fontFootnote
            }
        }
    }

    // Stage 1: Borderless solid raised outcome chips (sessions, projects, memory, decisions, files, thought)
    Column {
        visible: root.open
        width: root.width
        spacing: 8

        Flow {
            visible: root.hasChips
            width: parent.width
            spacing: 5

            TrailChip {
                visible: root.failedCount > 0
                caution: true
                dot: true
                label: qsTranslate("ChatWork", "%n failed", "", root.failedCount)
                onClicked: {
                    root.held()
                    const first = root.steps.find(step => step.status === "failed")
                    root.attention = first ? (first.id || "") : ""
                    root.railOpen = true
                }
            }
            TrailChip {
                visible: root.thoughts.length > 0
                active: root.thoughtOpen
                label: qsTranslate("ChatWork", "Thought")
                onClicked: {
                    root.held()
                    root.thoughtOpen = !root.thoughtOpen
                }
            }
            Repeater {
                model: root.touched

                AbstractButton {
                    id: targetChip

                    required property var modelData

                    implicitWidth: targetChipRow.implicitWidth + 18
                    implicitHeight: KodosiTheme.scaled(26)
                    hoverEnabled: true
                    activeFocusOnTab: true
                    onClicked: Models.Dosi.open(modelData.kind, modelData.value)

                    background: Raised {
                        radius: height / 2
                        fill: targetChip.hovered ? KodosiTheme.lifted : KodosiTheme.raised
                    }
                    contentItem: Row {
                        id: targetChipRow
                        anchors.centerIn: parent
                        spacing: 6

                        DosiMini {
                            anchors.verticalCenter: parent.verticalCenter
                            tool: targetChip.modelData.tool || ({})
                        }
                        PlainLabel {
                            anchors.verticalCenter: parent.verticalCenter
                            text: targetChip.modelData.label || targetChip.modelData.value || ""
                            color: KodosiTheme.inkMuted
                            font.pixelSize: KodosiTheme.fontCaption
                        }
                        KIcon {
                            anchors.verticalCenter: parent.verticalCenter
                            width: KodosiTheme.scaled(9)
                            height: KodosiTheme.scaled(9)
                            name: "open"
                            color: KodosiTheme.inkFaint
                        }
                    }
                }
            }
            TrailChip {
                visible: root.memories.length > 0
                active: root.memoryOpen
                iconName: "pin"
                label: qsTranslate("DosiSettings", "Memory")
                onClicked: {
                    root.held()
                    root.memoryOpen = !root.memoryOpen
                }
            }
            TrailChip {
                visible: root.decisions.length > 0
                active: root.decisionsOpen
                iconName: "check"
                readyIcon: true
                label: qsTranslate("kodosi::SessionChat", "%n decisions", "", root.decisions.length)
                onClicked: {
                    root.held()
                    root.decisionsOpen = !root.decisionsOpen
                }
            }
            TrailChip {
                visible: root.changedFiles.length > 0
                active: root.filesOpen
                label: qsTranslate("ChatWork", "Changed %n files", "", root.changedFiles.length)
                onClicked: {
                    root.held()
                    root.filesOpen = !root.filesOpen
                }
            }
            AbstractButton {
                id: allStepsBtn

                visible: root.steps.length > 0
                implicitWidth: allStepsRow.implicitWidth + 14
                implicitHeight: KodosiTheme.scaled(26)
                hoverEnabled: true
                activeFocusOnTab: true
                onClicked: {
                    root.held()
                    root.railOpen = !root.railOpen
                }

                background: Rectangle { color: "transparent" }
                contentItem: Row {
                    id: allStepsRow
                    anchors.centerIn: parent
                    spacing: 4

                    PlainLabel {
                        anchors.verticalCenter: parent.verticalCenter
                        text: root.railOpen ? qsTranslate("ChatWork", "Hide steps")
                            : qsTranslate("ChatWork", "All %n steps", "", root.stepCount > 0 ? root.stepCount : root.steps.length)
                        color: allStepsBtn.hovered ? KodosiTheme.inkMuted : KodosiTheme.inkFaint
                        font.pixelSize: KodosiTheme.fontCaption
                    }
                    KIcon {
                        anchors.verticalCenter: parent.verticalCenter
                        width: KodosiTheme.scaled(8)
                        height: KodosiTheme.scaled(8)
                        name: "disclosure"
                        rotation: root.railOpen ? 90 : 0
                        color: KodosiTheme.inkFaint

                        Behavior on rotation { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
                    }
                }
            }
        }

        // Bounded 160px Thought well
        Item {
            visible: root.thoughtOpen && root.thoughts.length > 0
            width: parent.width
            height: Math.min(160, thoughtText.implicitHeight + 20)

            Well {
                anchors.fill: parent
                radius: KodosiTheme.radiusSm
            }
            Flickable {
                anchors.fill: parent
                anchors.margins: 10
                clip: true
                contentWidth: width
                contentHeight: thoughtText.implicitHeight
                boundsBehavior: Flickable.StopAtBounds
                ScrollBar.vertical: KScrollBar {}

                KReadOnlyText {
                    id: thoughtText
                    width: parent.width
                    text: root.thoughts.join("\n\n")
                    color: KodosiTheme.inkMuted
                    font.pixelSize: KodosiTheme.fontFootnote
                    wrapMode: Text.Wrap
                }
            }
        }

        // Memory well
        Item {
            visible: root.memoryOpen && root.memories.length > 0
            width: parent.width
            height: memoryCol.implicitHeight + 20

            Well {
                anchors.fill: parent
                radius: KodosiTheme.radiusSm
            }
            Column {
                id: memoryCol
                x: 10
                y: 10
                width: parent.width - 20
                spacing: 6

                Repeater {
                    model: root.memories

                    Row {
                        id: memRow
                        required property var modelData
                        width: memoryCol.width
                        spacing: 6

                        KIcon {
                            y: 3
                            width: 10
                            height: 10
                            name: "pin"
                            color: KodosiTheme.inkFaint
                        }
                        KReadOnlyText {
                            width: parent.width - 16
                            text: memRow.modelData.receipt || ""
                            color: KodosiTheme.inkMuted
                            font.pixelSize: KodosiTheme.fontFootnote
                            wrapMode: Text.Wrap
                        }
                    }
                }
            }
        }

        // Decisions well
        Item {
            visible: root.decisionsOpen && root.decisions.length > 0
            width: parent.width
            height: decisionCol.implicitHeight + 20

            Well {
                anchors.fill: parent
                radius: KodosiTheme.radiusSm
            }
            Column {
                id: decisionCol
                x: 10
                y: 10
                width: parent.width - 20
                spacing: 6

                Repeater {
                    model: root.decisions

                    Column {
                        id: decItem
                        required property var modelData
                        width: decisionCol.width
                        spacing: 2

                        PlainLabel {
                            width: parent.width
                            text: decItem.modelData.question || ""
                            color: KodosiTheme.inkFaint
                            font.pixelSize: KodosiTheme.fontCaption
                            wrapMode: Text.WordWrap
                        }
                        Row {
                            spacing: 5

                            KIcon {
                                anchors.verticalCenter: parent.verticalCenter
                                width: 10
                                height: 10
                                name: decItem.modelData.skipped ? "empty" : "check"
                                color: decItem.modelData.skipped ? KodosiTheme.inkFaint : KodosiTheme.ready
                            }
                            PlainLabel {
                                anchors.verticalCenter: parent.verticalCenter
                                text: decItem.modelData.answered || ""
                                color: KodosiTheme.ink
                                font.pixelSize: KodosiTheme.fontFootnote
                            }
                        }
                    }
                }
            }
        }

        // Changed files well
        Item {
            visible: root.filesOpen && root.changedFiles.length > 0
            width: parent.width
            height: filesCol.implicitHeight + 20

            Well {
                anchors.fill: parent
                radius: KodosiTheme.radiusSm
            }
            Column {
                id: filesCol
                x: 10
                y: 10
                width: parent.width - 20
                spacing: 4

                Repeater {
                    model: root.changedFiles

                    Row {
                        id: fileRow
                        required property var modelData
                        width: filesCol.width
                        spacing: 6

                        KIcon {
                            anchors.verticalCenter: parent.verticalCenter
                            width: 10
                            height: 10
                            name: fileRow.modelData.action === "write" ? "compose" : "edit"
                            color: KodosiTheme.inkFaint
                        }
                        PlainLabel {
                            anchors.verticalCenter: parent.verticalCenter
                            width: parent.width - 16
                            text: fileRow.modelData.path || ""
                            color: KodosiTheme.ink
                            font.family: "monospace"
                            font.pixelSize: KodosiTheme.fontCaption
                            elide: Text.ElideLeft
                        }
                    }
                }
            }
        }

        // Stage 2: Trimmed vertical hairline rail BEHIND solid icon/sigil badges
        Item {
            visible: root.showRail && root.steps.length > 0
            width: parent.width
            height: railCol.implicitHeight + 4

            Rectangle {
                x: 10
                y: 14
                width: 1
                height: Math.max(0, railCol.implicitHeight - 28)
                color: KodosiTheme.hairline
            }
            Column {
                id: railCol
                x: 24
                width: parent.width - 24
                spacing: 2

                Repeater {
                    model: root.railOpen ? root.steps : []

                    StepLine {
                        required property var modelData
                        width: railCol.width
                        step: modelData
                        autoOpen: modelData.id === root.attention || modelData.id === root.revealTarget
                        onHeld: root.held()
                        onReveal: root.reveal(modelData)
                    }
                }
            }
        }
    }

    component StepLine: Column {
        id: line

        property var step: ({})
        property bool autoOpen: false
        property bool expanded: autoOpen && step.hasOutput === true
        readonly property string itemKind: step.itemKind || "tool"
        readonly property bool failed: step.status === "failed"
        readonly property bool isSigil: step.targetKind === "terminal" || step.targetKind === "project" || step.targetKind === "agent"

        signal held
        signal reveal

        spacing: 4
        onAutoOpenChanged: {
            if (autoOpen && step.hasOutput === true)
                expanded = true
        }

        Item {
            visible: line.itemKind === "tool"
            width: line.width
            height: KodosiTheme.scaled(28)

            // Solid badge sitting cleanly over the hairline rail
            Item {
                x: -24
                anchors.verticalCenter: parent.verticalCenter
                width: 22
                height: 22

                Rectangle {
                    anchors.fill: parent
                    radius: KodosiTheme.radiusXs + 2
                    color: KodosiTheme.ground
                }
                Raised {
                    visible: line.failed || !line.isSigil
                    anchors.fill: parent
                    anchors.margins: 1
                    radius: KodosiTheme.radiusXs
                    fill: KodosiTheme.raised
                }
                DosiMini {
                    visible: !line.failed && line.isSigil
                    anchors.centerIn: parent
                    tool: line.step
                }
                KIcon {
                    visible: line.failed
                    anchors.centerIn: parent
                    width: 11
                    height: 11
                    name: "warning"
                    solid: true
                    color: KodosiTheme.caution
                }
                KIcon {
                    visible: !line.failed && !line.isSigil
                    anchors.centerIn: parent
                    width: 10
                    height: 10
                    name: line.step.targetKind === "url" ? "web"
                        : line.step.targetKind === "file" ? "doc"
                        : line.step.targetKind === "query" ? "search"
                        : line.step.targetKind === "command" ? "prompt"
                        : line.step.icon || "tools"
                    color: KodosiTheme.inkMuted
                }
            }

            RowLayout {
                anchors.fill: parent
                spacing: 6

                AbstractButton {
                    id: stepBtn
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    enabled: line.step.hasOutput === true || line.step.openable === true
                    hoverEnabled: true
                    Accessible.name: line.step.receipt || ""
                    ToolTip.visible: hovered && !!(line.step.targetValue || "")
                    ToolTip.text: line.step.targetValue || ""
                    ToolTip.delay: Tip.delay
                    onClicked: {
                        if (line.step.hasOutput === true) {
                            line.held()
                            line.expanded = !line.expanded
                        } else if (line.step.openable === true) {
                            line.reveal()
                        }
                    }

                    background: Rectangle { color: "transparent" }
                    contentItem: RowLayout {
                        spacing: 6

                        PlainLabel {
                            Layout.fillWidth: true
                            text: line.step.receipt || ""
                            color: line.step.running || line.failed ? KodosiTheme.ink : KodosiTheme.inkMuted
                            font.family: "monospace"
                            font.pixelSize: KodosiTheme.fontCaption
                            elide: Text.ElideMiddle
                        }
                        Spinner {
                            visible: line.step.running === true
                            size: 10
                        }
                        Rectangle {
                            visible: line.failed
                            Layout.preferredWidth: 6
                            Layout.preferredHeight: 6
                            radius: 3
                            color: KodosiTheme.caution
                        }
                        KIcon {
                            visible: line.step.hasOutput === true
                            Layout.preferredWidth: KodosiTheme.scaled(9)
                            Layout.preferredHeight: KodosiTheme.scaled(9)
                            name: "disclosure"
                            rotation: line.expanded ? 90 : 0
                            color: KodosiTheme.inkFaint

                            Behavior on rotation { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
                        }
                    }
                }
                AbstractButton {
                    visible: line.step.openable === true
                    implicitWidth: 22
                    implicitHeight: KodosiTheme.scaled(24)
                    hoverEnabled: true
                    ToolTip.visible: hovered && !!(line.step.targetValue || "")
                    ToolTip.text: line.step.targetValue || ""
                    ToolTip.delay: Tip.delay
                    onClicked: line.reveal()

                    background: Rectangle { color: "transparent" }
                    contentItem: Item {
                        KIcon {
                            anchors.centerIn: parent
                            width: KodosiTheme.scaled(10)
                            height: KodosiTheme.scaled(10)
                            name: "open"
                            color: KodosiTheme.inkFaint
                        }
                    }
                }
            }
        }
        CodeWell {
            visible: line.itemKind === "tool" && line.expanded && line.step.hasOutput === true
            width: line.width
            output: line.step.output || ""
            look: KodosiTheme.look
        }
        KReadOnlyText {
            visible: line.itemKind === "text"
            width: line.width
            text: line.step.text || ""
            color: KodosiTheme.inkMuted
            font.pixelSize: KodosiTheme.fontFootnote
            wrapMode: Text.Wrap
        }
        Item {
            visible: line.itemKind === "question"
            width: line.width
            height: Math.max(KodosiTheme.scaled(28), qLabel.implicitHeight + 6)

            Item {
                x: -24
                anchors.verticalCenter: parent.verticalCenter
                width: 22
                height: 22

                Rectangle {
                    anchors.fill: parent
                    radius: KodosiTheme.radiusXs + 2
                    color: KodosiTheme.ground
                }
                Raised {
                    anchors.fill: parent
                    anchors.margins: 1
                    radius: KodosiTheme.radiusXs
                    fill: KodosiTheme.raised
                }
                KIcon {
                    anchors.centerIn: parent
                    width: 10
                    height: 10
                    name: line.step.skipped ? "empty" : "check"
                    color: line.step.skipped ? KodosiTheme.inkFaint : KodosiTheme.ready
                }
            }
            PlainLabel {
                id: qLabel
                anchors.verticalCenter: parent.verticalCenter
                width: parent.width
                text: (line.step.question || "") + " → " + (line.step.answered || "")
                color: KodosiTheme.inkMuted
                font.pixelSize: KodosiTheme.fontFootnote
                wrapMode: Text.WordWrap
            }
        }
    }
}
