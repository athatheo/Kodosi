pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

Item {
    id: root

    required property var facts
    required property var session
    required property string sessionId
    required property Look look
    property Models.SessionChat chat: null
    readonly property bool offersSettings: chat !== null && chat.commands.some(command => command.opens === "settings")
    readonly property string agent: session.program || ""
    readonly property var launcher: actions.launcher
    readonly property var models: launcher ? launcher.models[agent] || null : null
    readonly property string model: facts.model || ""
    readonly property string modelName: Models.Chats.modelName(model, models || ({}))
    readonly property var levels: {
        const offer = models ? models.models || [] : []
        const allowed = (offer.find(option => option.id === model) || {}).efforts || []
        return (models ? models.efforts || [] : []).filter(option => allowed.length === 0 || allowed.includes(option.id))
    }
    readonly property int level: levels.findIndex(option => option.id === facts.effort)
    readonly property string effortWords: level >= 0 ? Models.DesktopSettings.effortLabel(facts.effort) : facts.effort || ""
    readonly property string modeWords: (facts.mode || "").length > 0 ? facts.modeLabel || "" : ""
    readonly property bool context: facts.context !== undefined
    readonly property var limit: facts.limit || null
    readonly property var credits: facts.credits || null
    readonly property string creditsWords: credits ? qsTr("AI credits: %1").arg(credits.spent) : ""
    readonly property string spentWords: (facts.cost || "").length > 0 ? facts.cost : creditsWords
    readonly property bool useShown: context || limit !== null || spentWords.length > 0
    readonly property real modelWords: modeWords.length > 0 ? modeLabel.wordWidth : 0
    readonly property real useWords: useShown ? (context ? contextWords.implicitWidth - contextPercent.implicitWidth : 0)
        + (limit ? limitWords.implicitWidth - limitPercent.implicitWidth : 0) : 0
    readonly property var fitInput: [width, modelPart.visible, modelPart.implicitWidth, usePart.visible, usePart.implicitWidth,
        modelWords, useWords]
    property string form: "line"
    readonly property bool named: form !== "short"
    property double now: Date.now()

    function fit(): void {
        if (width <= 0)
            return
        const short = form === "short"
        const model = modelPart.visible ? modelPart.implicitWidth + (short ? modelWords : 0) : 0
        const use = usePart.visible ? usePart.implicitWidth + (short ? useWords : 0) : 0
        const room = short ? width - 1 : width
        form = model + use + (model > 0 && use > 0 ? grid.columnSpacing : 0) <= room ? "line" : "short"
    }
    function levelInk(level: string, ink: color): color {
        return level === "reached" ? look.danger : level === "near" ? look.caution : ink
    }
    function loadModels(): void {
        if (launcher && agent.length > 0 && models === null)
            launcher.loadModels(agent)
    }
    function openModel(): void {
        if (modelKey.visible)
            actions.open()
    }
    function openUsage(): void {
        if (usageKey.visible)
            usage.open()
    }
    function openSettings(): void {
        if (settingsKey.visible)
            settings.open()
    }

    implicitHeight: 30
    objectName: "chat.facts"

    Component.onCompleted: {
        if (launcher)
            launcher.refresh(false)
        loadModels()
    }
    onAgentChanged: loadModels()
    onLauncherChanged: loadModels()
    onFitInputChanged: fit()

    Connections {
        function onAgentsChanged() {
            root.loadModels()
        }

        target: root.launcher
    }

    component ModeMark: Row {
        id: mark

        property string icon: ""
        property string word: ""
        property bool named: true
        property color ink: KodosiTheme.look.ink
        readonly property real wordWidth: wordLabel.implicitWidth + spacing
        readonly property bool hovered: markHover.hovered

        spacing: 4
        Accessible.role: Accessible.StaticText
        Accessible.name: word

        HoverHandler { id: markHover }
        KIcon {
            anchors.verticalCenter: parent.verticalCenter
            width: KodosiTheme.scaled(12)
            height: KodosiTheme.scaled(12)
            name: mark.icon || "hand"
            strokeWidth: 2.2
            color: mark.ink
        }
        PlainLabel {
            id: wordLabel

            anchors.verticalCenter: parent.verticalCenter
            visible: mark.named
            text: mark.word
            color: mark.ink
            font.pixelSize: KodosiTheme.fontFootnote
            font.weight: Font.Medium
            Accessible.ignored: true
        }
    }
    component ModelFace: Row {
        id: face

        property Look look: KodosiTheme.look
        property color ink: look.ink
        property string name: ""
        property int level: -1
        property int levels: 0
        property string effort: ""
        property string modeIcon: ""
        property string modeWord: ""
        property bool named: true
        readonly property real wordWidth: modeWord.length > 0 ? mode.wordWidth : 0
        readonly property bool barsHovered: barsHover.hovered
        readonly property bool modeHovered: mode.hovered

        spacing: 6

        PlainLabel {
            anchors.verticalCenter: parent.verticalCenter
            width: Math.min(implicitWidth, 160)
            text: face.name
            color: face.ink
            font.pixelSize: KodosiTheme.fontFootnote
            font.weight: Font.Medium
            elide: Text.ElideMiddle
        }
        EffortBars {
            anchors.verticalCenter: parent.verticalCenter
            visible: face.level >= 0
            level: face.level
            count: face.levels
            barHeight: 10
            barWidth: 2
            lit: face.look.accent
            unlit: KodosiTheme.alpha(face.look.ink, 0.2)

            HoverHandler { id: barsHover }
        }
        PlainLabel {
            anchors.verticalCenter: parent.verticalCenter
            visible: face.level < 0 && face.effort.length > 0
            text: face.effort
            color: face.ink
            font.pixelSize: KodosiTheme.fontFootnote
            font.weight: Font.Medium
        }
        PlainLabel {
            anchors.verticalCenter: parent.verticalCenter
            visible: face.modeWord.length > 0
            text: "·"
            color: face.look.inkFaint
            font.pixelSize: KodosiTheme.fontFootnote
            font.weight: Font.Medium
            Accessible.ignored: true
        }
        ModeMark {
            id: mode

            anchors.verticalCenter: parent.verticalCenter
            visible: face.modeWord.length > 0
            icon: face.modeIcon
            word: face.modeWord
            named: face.named
            ink: face.ink
        }
    }
    // A fact that opens something: quiet words on the composer's own face, which rise as a key
    // under the pointer, under a press and while what the key opens shows.
    component FactKey: AbstractButton {
        id: key

        property bool open: false
        property alias marks: marksRow.data
        readonly property bool lit: hovered || down || open
        readonly property color ink: lit ? root.look.ink : root.look.inkMuted

        implicitWidth: marksRow.implicitWidth + 20
        implicitHeight: 30
        hoverEnabled: true
        activeFocusOnTab: true
        Accessible.role: Accessible.ButtonMenu
        ToolTip.delay: Tip.delay

        background: Bezel {
            visible: key.lit
            radius: height / 2
            quiet: true
            look: root.look
            pressed: key.down
            fill: root.look.buttonFace(true)
        }
        contentItem: Item {
            Row {
                id: marksRow

                x: 10
                anchors.verticalCenter: parent.verticalCenter
                spacing: 6
            }
        }

        KFocusIndicator {
            active: key.visualFocus
            color: root.look.accent
        }
    }
    component Fact: Item {
        id: fact

        property string tip: ""
        property Look look: KodosiTheme.look
        default property alias marks: markRow.data

        implicitWidth: markRow.implicitWidth + 20
        implicitHeight: 30
        Accessible.role: Accessible.StaticText
        Accessible.name: tip
        ToolTip.visible: hover.hovered
        ToolTip.text: tip
        ToolTip.delay: Tip.delay

        HoverHandler { id: hover }
        Row {
            id: markRow

            x: 10
            anchors.verticalCenter: parent.verticalCenter
            spacing: 4
        }
    }
    component UsageLine: Row {
        id: usageLine

        property string title: ""
        property string detail: ""
        property Look look: KodosiTheme.look
        default property alias sign: signBox.data

        spacing: 10
        Accessible.role: Accessible.StaticText
        Accessible.name: detail.length > 0 ? title + ", " + detail : title

        Item {
            id: signBox

            anchors.verticalCenter: parent.verticalCenter
            width: 22
            height: 22
        }
        Column {
            anchors.verticalCenter: parent.verticalCenter
            spacing: 2

            PlainLabel {
                text: usageLine.title
                color: usageLine.look.ink
                font.pixelSize: KodosiTheme.fontFootnote
            }
            PlainLabel {
                visible: text.length > 0
                text: usageLine.detail
                color: usageLine.look.inkMuted
                font.pixelSize: KodosiTheme.fontCaption
                font.features: { "tnum": 1 }
            }
        }
    }

    Flickable {
        id: strip

        anchors.fill: parent
        contentWidth: grid.implicitWidth
        contentHeight: height
        flickableDirection: Flickable.HorizontalFlick
        boundsBehavior: Flickable.StopAtBounds
        interactive: contentWidth > width + 0.5
        clip: interactive

        onInteractiveChanged: {
            if (!interactive)
                returnToBounds()
        }

        Grid {
            id: grid

            columns: 2
            columnSpacing: 0
            verticalItemAlignment: Grid.AlignVCenter

            Row {
                id: modelPart

                visible: root.model.length > 0 || root.modeWords.length > 0

                FactKey {
                    id: modelKey

                    anchors.verticalCenter: parent.verticalCenter
                    visible: root.model.length > 0 && actions.changesAgent
                    open: actions.visible
                    objectName: "stage.tile." + root.sessionId + ".chat.model"
                    Accessible.name: qsTr("Model")
                    Accessible.description: [root.modelName, root.effortWords, root.modeWords].filter(part => part.length > 0).join(", ")
                    ToolTip.visible: hovered && !actions.visible
                    ToolTip.text: keyFace.barsHovered ? root.effortWords : keyFace.modeHovered && !root.named ? root.modeWords : qsTr("Model")
                    marks: [
                        ModelFace {
                            id: keyFace

                            anchors.verticalCenter: parent.verticalCenter
                            look: root.look
                            ink: modelKey.ink
                            name: root.modelName
                            level: root.level
                            levels: root.levels.length
                            effort: root.facts.effort || ""
                            modeIcon: root.facts.modeIcon || ""
                            modeWord: root.modeWords
                            named: root.named
                        },
                        KIcon {
                            anchors.verticalCenter: parent.verticalCenter
                            width: KodosiTheme.scaled(9)
                            height: KodosiTheme.scaled(9)
                            name: "chevron-down"
                            strokeWidth: 2.8
                            color: modelKey.open ? root.look.accentStrong : root.look.inkFaint
                            rotation: modelKey.open ? 180 : 0

                            Behavior on rotation { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
                        }
                    ]
                    onClicked: root.openModel()

                    SessionActionsMenu {
                        id: actions

                        y: -height - 6
                        agentOnly: true
                        session: root.session
                        sessionId: root.sessionId
                        identifier: "stage.tile." + root.sessionId
                    }
                }
                ModelFace {
                    id: plainFace

                    anchors.verticalCenter: parent.verticalCenter
                    visible: root.model.length > 0 && !actions.changesAgent
                    height: 30
                    leftPadding: 10
                    rightPadding: 10
                    look: root.look
                    ink: root.look.inkMuted
                    name: root.modelName
                    level: root.level
                    levels: root.levels.length
                    effort: root.facts.effort || ""
                    modeIcon: root.facts.modeIcon || ""
                    modeWord: root.modeWords
                    named: root.named
                    Accessible.role: Accessible.StaticText
                    Accessible.name: [root.modelName, root.effortWords, root.modeWords].filter(part => part.length > 0).join(", ")
                }
                ModeMark {
                    id: modeLabel

                    anchors.verticalCenter: parent.verticalCenter
                    visible: root.model.length === 0 && root.modeWords.length > 0
                    height: 30
                    leftPadding: 10
                    rightPadding: 10
                    icon: root.facts.modeIcon || ""
                    word: root.modeWords
                    named: root.named
                    ink: root.look.inkMuted
                    ToolTip.visible: hovered && !root.named
                    ToolTip.text: root.modeWords
                    ToolTip.delay: Tip.delay
                }
            }
            Row {
                id: usePart

                visible: root.useShown || (root.facts.background ?? 0) > 0 || root.offersSettings
                spacing: 0

                FactKey {
                    id: usageKey

                    anchors.verticalCenter: parent.verticalCenter
                    visible: root.useShown
                    open: usage.visible
                    objectName: "chat.usage.key"
                    Accessible.name: qsTr("Usage")
                    Accessible.description: [root.context ? qsTr("Context: %1% used").arg(root.facts.context) : "",
                        root.limit ? root.limit.spoken || "" : "", root.context || root.limit !== null ? root.facts.cost || "" : root.spentWords]
                        .filter(part => part.length > 0).join(", ")
                    ToolTip.visible: hovered && !usage.visible
                    ToolTip.text: qsTr("Usage")
                    marks: Row {
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 8

                        Row {
                            anchors.verticalCenter: parent.verticalCenter
                            visible: root.context
                            spacing: 4

                            UsageRing {
                                anchors.verticalCenter: parent.verticalCenter
                                width: 12
                                height: 12
                                lineWidth: 2
                                look: root.look
                                limit: ({ used: root.facts.context ?? 0, level: root.facts.contextLevel || "normal" })
                            }
                            PlainLabel {
                                id: contextWords

                                anchors.verticalCenter: parent.verticalCenter
                                visible: root.named
                                text: qsTr("%1% context").arg(root.facts.context ?? 0)
                                color: root.levelInk(root.facts.contextLevel || "", usageKey.ink)
                                font.pixelSize: KodosiTheme.fontFootnote
                                font.weight: Font.Medium
                                font.features: { "tnum": 1 }
                            }
                            PlainLabel {
                                id: contextPercent

                                anchors.verticalCenter: parent.verticalCenter
                                visible: !root.named
                                text: qsTr("%1%").arg(root.facts.context ?? 0)
                                color: root.levelInk(root.facts.contextLevel || "", usageKey.ink)
                                font.pixelSize: KodosiTheme.fontFootnote
                                font.weight: Font.Medium
                                font.features: { "tnum": 1 }
                            }
                        }
                        Row {
                            anchors.verticalCenter: parent.verticalCenter
                            visible: root.limit !== null
                            spacing: 4

                            UsageRing {
                                anchors.verticalCenter: parent.verticalCenter
                                width: 12
                                height: 12
                                lineWidth: 2
                                look: root.look
                                limit: root.limit
                            }
                            PlainLabel {
                                id: limitWords

                                anchors.verticalCenter: parent.verticalCenter
                                visible: root.named
                                text: qsTr("%1 %2%").arg(root.limit ? root.limit.window : "").arg(root.limit ? root.limit.used : 0)
                                color: root.levelInk(root.limit ? root.limit.level : "", usageKey.ink)
                                font.pixelSize: KodosiTheme.fontFootnote
                                font.weight: Font.Medium
                                font.features: { "tnum": 1 }
                            }
                            PlainLabel {
                                id: limitPercent

                                anchors.verticalCenter: parent.verticalCenter
                                visible: !root.named
                                text: qsTr("%1%").arg(root.limit ? root.limit.used : 0)
                                color: root.levelInk(root.limit ? root.limit.level : "", usageKey.ink)
                                font.pixelSize: KodosiTheme.fontFootnote
                                font.weight: Font.Medium
                                font.features: { "tnum": 1 }
                            }
                        }
                        PlainLabel {
                            anchors.verticalCenter: parent.verticalCenter
                            visible: !root.context && root.limit === null
                            text: root.spentWords
                            color: usageKey.ink
                            font.pixelSize: KodosiTheme.fontFootnote
                            font.weight: Font.Medium
                            font.features: { "tnum": 1 }
                        }
                    }
                    onClicked: {
                        if (usage.visible)
                            usage.close()
                        else
                            root.openUsage()
                    }

                    KPopover {
                        id: usage

                        y: -height - 6
                        width: Math.max(240 + leftPadding + rightPadding, implicitWidth)
                        padding: 14
                        focus: true
                        closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutsideParent
                        objectName: "chat.usage"
                        onAboutToShow: root.now = Date.now()

                        contentItem: Column {
                            spacing: 12

                            UsageLine {
                                visible: root.context
                                title: qsTr("Context: %1% used").arg(root.facts.context ?? 0)
                                detail: root.facts.tokens || ""
                                look: root.look

                                UsageRing {
                                    anchors.centerIn: parent
                                    width: 20
                                    height: 20
                                    lineWidth: 2.5
                                    look: root.look
                                    limit: ({ used: root.facts.context ?? 0, level: root.facts.contextLevel || "normal" })
                                }
                            }
                            Repeater {
                                model: root.facts.limits || []

                                UsageLine {
                                    id: limitLine

                                    required property var modelData
                                    readonly property string resets: Models.Launcher.timeToReset(modelData, root.now)

                                    title: modelData.spoken || ""
                                    detail: resets.length > 0 ? qsTr("Resets in %1").arg(resets) : ""
                                    look: root.look

                                    UsageDial {
                                        anchors.centerIn: parent
                                        limit: limitLine.modelData
                                        size: 22
                                        look: root.look
                                        Accessible.ignored: true
                                    }
                                }
                            }
                            UsageLine {
                                id: creditsLine

                                readonly property bool limited: root.credits?.limit !== undefined

                                visible: root.credits !== null
                                title: root.creditsWords
                                detail: limited ? qsTr("Limit for this conversation: %1").arg(root.credits.limit) : qsTr("This conversation")
                                look: root.look

                                UsageRing {
                                    anchors.centerIn: parent
                                    visible: creditsLine.limited
                                    width: 20
                                    height: 20
                                    lineWidth: 2.5
                                    look: root.look
                                    limit: creditsLine.limited ? root.credits : null
                                }
                                Rectangle {
                                    anchors.centerIn: parent
                                    visible: !creditsLine.limited
                                    width: 18
                                    height: 18
                                    radius: 9
                                    color: "transparent"
                                    border.width: 1.5
                                    border.color: root.look.inkMuted

                                    KIcon {
                                        anchors.centerIn: parent
                                        width: KodosiTheme.scaled(10)
                                        height: KodosiTheme.scaled(10)
                                        name: "sparkle"
                                        filled: true
                                        strokeWidth: 1
                                        color: root.look.inkMuted
                                    }
                                }
                            }
                            UsageLine {
                                visible: (root.facts.cost || "").length > 0
                                title: qsTr("This conversation")
                                detail: root.facts.cost || ""
                                look: root.look

                                Rectangle {
                                    anchors.centerIn: parent
                                    width: 18
                                    height: 18
                                    radius: 9
                                    color: "transparent"
                                    border.width: 1.5
                                    border.color: root.look.inkMuted

                                    PlainLabel {
                                        anchors.centerIn: parent
                                        text: "$"
                                        color: root.look.inkMuted
                                        font.pixelSize: KodosiTheme.fontCaption
                                        font.weight: Font.DemiBold
                                    }
                                }
                            }
                        }
                    }
                }
                FactKey {
                    id: settingsKey

                    anchors.verticalCenter: parent.verticalCenter
                    visible: root.offersSettings
                    open: settings.visible
                    objectName: "chat.settings.key"
                    Accessible.name: qsTr("Settings")
                    ToolTip.visible: hovered && !settings.visible
                    ToolTip.text: qsTr("Settings")
                    marks: KIcon {
                        anchors.verticalCenter: parent.verticalCenter
                        width: KodosiTheme.scaled(13)
                        height: KodosiTheme.scaled(13)
                        name: "gear"
                        strokeWidth: 1.9
                        color: settingsKey.ink
                    }
                    onClicked: {
                        if (settings.visible)
                            settings.close()
                        else
                            root.openSettings()
                    }

                    KPopover {
                        id: settings

                        y: -height - 6
                        width: 420
                        padding: 12
                        focus: true
                        closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutsideParent
                        objectName: "chat.settings"
                        onAboutToShow: root.chat.askSettings()

                        contentItem: ChatSettings {
                            chat: root.chat
                            look: root.look
                        }
                    }
                }
                Fact {
                    id: backgroundFact

                    anchors.verticalCenter: parent.verticalCenter
                    visible: (root.facts.background ?? 0) > 0
                    tip: qsTr("%n commands run in the background", "", root.facts.background ?? 0)
                    look: root.look

                    KIcon {
                        anchors.verticalCenter: parent.verticalCenter
                        width: KodosiTheme.scaled(13)
                        height: KodosiTheme.scaled(13)
                        name: "refresh"
                        strokeWidth: 2.2
                        color: root.look.inkMuted
                    }
                    PlainLabel {
                        anchors.verticalCenter: parent.verticalCenter
                        text: String(root.facts.background ?? 0)
                        color: root.look.inkMuted
                        font.pixelSize: KodosiTheme.fontFootnote
                    }
                }
            }
        }
    }
}
