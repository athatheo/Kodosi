pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

Item {
    id: root

    property bool listening: false
    property bool following: true
    property bool thinking: false
    property bool settled: false
    readonly property var details: Models.Dosi.details
    readonly property var rows: Models.Dosi.rows
    readonly property bool thinkingStarts: rows.length === 0 || rows[rows.length - 1].kind === "person"
    property var opened: []

    signal settingsRequested
    signal composerRequested

    function find(): void {
        findBar.find()
    }
    function rowHits(row: var, needle: string): var {
        const has = text => !!text && String(text).toLowerCase().includes(needle)
        const hits = []
        const topWords = row.kind === "work"
            ? []
            : [row.text, row.name, row.question, row.answered, ...(row.files || []), ...(row.options || []), ...(row.outputs || [])]
        if (topWords.some(has))
            hits.push(row.id || "")
        for (const thought of row.thoughts || []) {
            if (has(thought)) {
                hits.push("thought")
                break
            }
        }
        for (const step of row.steps || []) {
            if ([step.receipt, step.targetValue, step.output, step.text, step.question, step.answered].some(has))
                hits.push(step.id || row.id || "")
        }
        return hits
    }
    function revealHit(rowIndex: int): void {
        if (rowIndex < 0 || rowIndex >= root.rows.length)
            return
        const row = root.rows[rowIndex]
        if (row && row.id && !root.opened.includes(row.id))
            root.opened = root.opened.concat([row.id])
    }

    function think(): void {
        if (!Models.Dosi.pending) {
            thinkingDelay.stop()
            thinking = false
        } else if (!thinking && !thinkingDelay.running) {
            if (thinkingStarts)
                thinking = true
            else
                thinkingDelay.restart()
        }
    }
    function toEnd(): void {
        if (root.following && !findBar.visible)
            list.positionViewAtEnd()
    }
    function showLatest(): void {
        root.following = true
        latest.from = list.contentY
        latest.to = Math.max(list.originY - list.topMargin, list.originY + list.contentHeight + list.bottomMargin - list.height)
        latest.restart()
    }

    objectName: "dosi.thread"
    Accessible.role: Accessible.List
    Accessible.name: qsTr("Conversation with Dosi")

    Connections {
        function onChanged() {
            if (Models.Dosi.empty) {
                actions.discard()
                root.following = true
                root.settled = false
            }
            if (root.opened.length)
                root.opened = root.opened.filter(id => root.rows.some(row => row.id === id))
            root.think()
            if (!root.settled && root.rows.length > 0)
                Qt.callLater(() => root.settled = true)
        }

        target: Models.Dosi
    }
    Timer {
        id: thinkingDelay
        interval: 600
        onTriggered: root.thinking = Models.Dosi.pending
    }
    Component.onCompleted: {
        think()
        if (root.rows.length > 0)
            Qt.callLater(() => root.settled = true)
    }

    ChatFindBar {
        id: findBar
        x: 8
        width: root.width - 16
        look: KodosiTheme.look
        thread: Models.Dosi.thread
        hitsOf: root.rowHits
        onClosed: root.composerRequested()
        onCurrentHitChanged: {
            if (currentHit) {
                root.following = false
                root.revealHit(currentHit.row)
                Qt.callLater(() => { if (findBar.matchRow >= 0) list.positionViewAtIndex(findBar.matchRow, ListView.Center) })
            }
        }
    }
    ChatMessageMenu {
        id: actions
        draftable: !Models.Dosi.asking && ["idle", "working"].includes(Models.Dosi.state)
        draft: Models.Dosi.draft
        onWriteDraft: words => {
            Models.Dosi.draft = words
            root.composerRequested()
        }
        onFindRequested: root.find()
    }
    ChatList {
        id: list

        anchors.fill: parent
        anchors.topMargin: findBar.visible ? findBar.height + 4 : 0
        clip: true
        topMargin: 10
        bottomMargin: 8
        leftMargin: 14
        rightMargin: 14
        boundsBehavior: Flickable.StopAtBounds
        thread: Models.Dosi.thread
        ScrollBar.vertical: KScrollBar {}

        onContentHeightChanged: Qt.callLater(root.toEnd)
        onHeightChanged: Qt.callLater(root.toEnd)
        onCountChanged: Qt.callLater(root.toEnd)
        onMovingVerticallyChanged: {
            if (movingVertically && !atYEnd)
                root.following = false
        }
        onContentYChanged: {
            if (movingVertically && !atYEnd)
                root.following = false
        }
        onAtYEndChanged: {
            if (atYEnd && !findBar.visible)
                root.following = true
        }

        NumberAnimation {
            id: latest
            target: list
            property: "contentY"
            duration: KodosiTheme.motionSoft
            easing.type: Easing.OutCubic
        }

        header: Item {
            width: ListView.view.width - 28
            height: root.details.earlier ? 40 : 0
            visible: root.details.earlier === true

            KButton {
                anchors.centerIn: parent
                compact: true
                variant: KButton.Ghost
                iconName: "arrow-up"
                text: qsTr("Earlier")
                enabled: root.details.loadingEarlier !== true
                objectName: "dosi.earlier"
                Accessible.id: objectName
                onClicked: {
                    root.following = false
                    Models.Dosi.loadEarlier()
                }
            }
        }
        footer: Column {
            width: ListView.view.width - 28

            Item {
                readonly property real gap: root.thinkingStarts ? 12 : 6

                width: parent.width
                height: visible ? gap + 18 : 0
                visible: root.thinking && Models.Dosi.pending
                opacity: thinkingArrive.progress
                transform: Arrive { id: thinkingArrive; rise: 8 }
                onVisibleChanged: {
                    if (visible)
                        thinkingArrive.play()
                }

                DosiFace {
                    y: parent.gap
                    visible: root.thinkingStarts
                    size: 20
                    mood: Models.Dosi.mood
                    still: true
                }
                PlainLabel {
                    x: 42
                    y: parent.gap
                    height: KodosiTheme.scaled(18)
                    verticalAlignment: Text.AlignVCenter
                    text: qsTr("thinking")
                    color: KodosiTheme.inkFaint
                    font.family: "monospace"
                    font.pixelSize: KodosiTheme.fontCaption
                    objectName: "dosi.thinking"
                }
            }
            Item {
                width: parent.width
                height: away.visible ? 28 : 0

                Row {
                    id: away
                    x: 28
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 7
                    visible: (root.details.remote || "").length > 0 && Models.Dosi.state === "working"

                    KIcon {
                        anchors.verticalCenter: parent.verticalCenter
                        width: KodosiTheme.scaled(11)
                        height: KodosiTheme.scaled(11)
                        name: "machines"
                        color: KodosiTheme.inkFaint
                    }
                    ShimmerText {
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTr("Working on %1").arg(root.details.remote || "")
                        color: KodosiTheme.inkFaint
                        font.pixelSize: KodosiTheme.fontCaption
                    }
                }
            }
        }
        displaced: Transition {
            NumberAnimation { property: "y"; duration: KodosiTheme.motionSpring; easing.type: Easing.OutCubic }
        }

        delegate: Item {
            id: entry

            required property var modelData
            required property int index
            readonly property var row: modelData
            readonly property string kind: row.kind || ""
            readonly property real gap: kind === "divider" ? 14 : kind === "person" ? 12 : row.starts ? 12 : 6
            readonly property bool message: (kind === "person" || kind === "text") && !row.live && !!row.text

            width: ListView.view.width - 28
            height: gap + body.height
            transformOrigin: Item.Bottom
            ListView.onAdd: if (root.settled && !KodosiTheme.reduceMotion) arrive.restart()
            activeFocusOnTab: message
            Keys.onPressed: event => {
                if (entry.message && (event.key === Qt.Key_Menu || (event.key === Qt.Key_F10 && (event.modifiers & Qt.ShiftModifier)))) {
                    actions.showFor(entry, entry.row.text, 16, Math.min(entry.height, 32))
                    event.accepted = true
                }
            }
            TapHandler {
                enabled: entry.message
                acceptedButtons: Qt.RightButton
                onTapped: point => actions.showFor(entry, entry.row.text, point.position.x, point.position.y)
            }
            Rectangle {
                x: -7
                y: entry.gap
                width: 2
                height: body.height
                color: KodosiTheme.accentStrong
                visible: entry.index === findBar.matchRow || entry.activeFocus
            }

            ParallelAnimation {
                id: arrive

                NumberAnimation { target: entry; property: "opacity"; from: 0; to: 1; duration: KodosiTheme.motionFade }
                NumberAnimation { target: entry; property: "scale"; from: 0.97; to: 1; duration: KodosiTheme.motionSpring; easing.type: Easing.OutCubic }
            }
            Loader {
                id: body
                y: entry.gap
                width: entry.width
                sourceComponent: entry.kind === "divider" ? dividerView : entry.kind === "person" ? personView : turnView
            }
            Component {
                id: dividerView
                Item {
                    height: KodosiTheme.scaled(16)

                    Rectangle {
                        anchors.left: parent.left
                        anchors.right: label.left
                        anchors.rightMargin: 8
                        anchors.verticalCenter: parent.verticalCenter
                        height: 1
                        color: KodosiTheme.alpha(KodosiTheme.hairline, 0.45)
                    }
                    PlainLabel {
                        id: label
                        anchors.centerIn: parent
                        text: entry.row.label || ""
                        color: KodosiTheme.inkFaint
                        font.family: "monospace"
                        font.pixelSize: KodosiTheme.fontCaption2
                        font.letterSpacing: 0.4
                    }
                    Rectangle {
                        anchors.left: label.right
                        anchors.leftMargin: 8
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        height: 1
                        color: KodosiTheme.alpha(KodosiTheme.hairline, 0.45)
                    }
                }
            }
            Component {
                id: personView
                Item {
                    height: bubble.height + (waiting.visible ? waiting.height + 4 : 0)

                    PersonBubble {
                        id: bubble

                        width: parent.width
                        text: entry.row.text || ""
                        files: entry.row.files || []
                        onLinkActivated: link => linkReview.follow(link, entry.row.computer || "")
                    }
                    Row {
                        id: waiting
                        anchors.right: parent.right
                        anchors.top: bubble.bottom
                        anchors.topMargin: 4
                        spacing: 4
                        visible: (entry.row.waiting || "").length > 0

                        KIcon {
                            anchors.verticalCenter: parent.verticalCenter
                            width: KodosiTheme.scaled(10)
                            height: KodosiTheme.scaled(10)
                            name: "clock"
                            color: KodosiTheme.inkFaint
                        }
                        PlainLabel {
                            anchors.verticalCenter: parent.verticalCenter
                            text: entry.row.cancellation || qsTr("Waiting for %1").arg(entry.row.waiting || "")
                            color: KodosiTheme.inkFaint
                            font.pixelSize: KodosiTheme.fontFootnote
                        }
                        KIconButton {
                            anchors.verticalCenter: parent.verticalCenter
                            glyph: "close"
                            size: 20
                            objectName: "dosi.waiting.remove"
                            visible: !entry.row.cancellation
                            Accessible.id: objectName
                            Accessible.name: qsTr("Do not send")
                            onClicked: Models.Dosi.unqueue(entry.row.id)
                        }
                    }
                }
            }
            Component {
                id: turnView
                Item {
                    height: content.height

                    DosiFace {
                        visible: entry.row.starts === true
                        size: 20
                        mood: entry.row.turn === Models.Dosi.liveTurn ? Models.Dosi.mood : "resting"
                        still: true
                    }
                    Loader {
                        id: content
                        x: 28
                        width: parent.width - 28
                        sourceComponent: entry.kind === "text" ? proseView
                            : entry.kind === "reasoning" || entry.kind === "canvasFile" ? traceView
                            : entry.kind === "work" ? stepsView
                            : entry.kind === "question" ? questionView : noticeView
                    }
                }
            }
            Component {
                id: proseView
                AgentProse {
                    rows: Models.Dosi.prose(entry.row.id)
                    live: entry.row.live === true
                    onLinkActivated: link => linkReview.follow(link, entry.row.computer || "")
                }
            }
            Component {
                id: traceView
                ChatTrace {
                    line: entry.row
                    open: root.opened.includes(entry.row.id)
                    available: !!entry.row.canvasId && !!entry.row.key
                    onHeld: root.following = false
                    look: KodosiTheme.look
                    onToggleRequested: {
                        root.following = false
                        root.opened = open ? root.opened.filter(id => id !== entry.row.id) : root.opened.concat(entry.row.id)
                    }
                    onFileRequested: key => Models.Dosi.show(entry.row.id, entry.row.canvasId, key)
                }
            }
            Component {
                id: stepsView
                DosiSteps {
                    row: entry.row
                    revealTarget: entry.index === findBar.matchRow ? findBar.matchTarget : ""
                    onHeld: root.following = false
                }
            }
            Component {
                id: questionView
                DosiQuestion {
                    row: entry.row
                }
            }
            Component {
                id: noticeView
                Item {
                    id: notice

                    readonly property bool fresh: entry.row.tone === "fresh"
                    readonly property bool stopped: entry.row.tone === "stopped" || fresh

                    height: stopped ? KodosiTheme.scaled(22) : card.height

                    Item {
                        visible: parent.stopped
                        width: stoppedLabel.implicitWidth + 18
                        height: KodosiTheme.scaled(22)

                        Raised {
                            anchors.fill: parent
                            radius: height / 2
                            fill: KodosiTheme.raised
                        }
                        PlainLabel {
                            id: stoppedLabel
                            anchors.centerIn: parent
                            text: notice.fresh ? qsTr("Fresh start") : qsTr("Stopped")
                            color: KodosiTheme.inkFaint
                            font.family: "monospace"
                            font.pixelSize: KodosiTheme.fontCaption2
                        }
                    }
                    Item {
                        id: card
                        visible: !parent.stopped
                        width: parent.width
                        height: cardColumn.implicitHeight + 22

                        Raised {
                            anchors.fill: parent
                            radius: KodosiTheme.radiusLg
                            fill: KodosiTheme.raised
                        }
                        Column {
                            id: cardColumn
                            x: 12
                            y: 11
                            width: parent.width - 24
                            spacing: 7

                            Row {
                                spacing: 8

                                KIcon {
                                    anchors.verticalCenter: parent.verticalCenter
                                    width: KodosiTheme.scaled(13)
                                    height: KodosiTheme.scaled(13)
                                    name: entry.row.tone === "signIn" ? "key" : "warning"
                                    solid: true
                                    color: KodosiTheme.caution
                                }
                                PlainLabel {
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: entry.row.tone === "signIn" ? qsTr("Dosi needs you to sign in") : qsTr("Dosi stopped")
                                    color: KodosiTheme.ink
                                    font.pixelSize: KodosiTheme.fontFootnote
                                    font.weight: Font.DemiBold
                                }
                            }
                            KReadOnlyText {
                                width: parent.width
                                visible: (entry.row.text || "").length > 0
                                text: entry.row.text || ""
                                color: KodosiTheme.inkMuted
                                font.pixelSize: KodosiTheme.fontFootnote
                            }
                            KButton {
                                visible: entry.row.tone === "signIn" && !entry.row.computer && entry.index === root.rows.length - 1
                                compact: true
                                text: qsTr("Open Settings")
                                onClicked: root.settingsRequested()
                            }
                        }
                    }
                }
            }
        }
    }
    Column {
        anchors.centerIn: parent
        width: Math.min(parent.width - 48, 300)
        spacing: 14
        visible: Models.Dosi.empty
        opacity: welcome.progress
        transform: Arrive { id: welcome; rise: 8 }
        onVisibleChanged: {
            if (visible)
                welcome.play()
        }

        DosiFace {
            anchors.horizontalCenter: parent.horizontalCenter
            size: 58
            mood: Models.Dosi.mood === "resting" && root.listening ? "listening" : Models.Dosi.mood
        }
        PlainLabel {
            anchors.horizontalCenter: parent.horizontalCenter
            text: qsTr("Your personal assistant in Kodosi")
            color: KodosiTheme.inkMuted
            font.pixelSize: KodosiTheme.fontCallout
        }
        Column {
            anchors.horizontalCenter: parent.horizontalCenter
            spacing: 6

            Repeater {
                model: [qsTr("What needs me?"), qsTr("Sum up my projects"), qsTr("Tell me when my agents finish")]

                KButton {
                    id: ask

                    required property string modelData
                    required property int index

                    anchors.horizontalCenter: parent.horizontalCenter
                    compact: true
                    text: modelData
                    enabled: Models.Dosi.state !== "unavailable"
                    opacity: askArrive.progress
                    transform: Arrive { id: askArrive; delay: 200 + ask.index * 60; rise: 6 }
                    onVisibleChanged: {
                        if (visible)
                            askArrive.play()
                    }
                    Component.onCompleted: askArrive.play()
                    onClicked: Models.Dosi.send(modelData)
                }
            }
        }
    }
    LatestKey {
        shown: !root.following
        objectName: "dosi.latest"
        onClicked: root.showLatest()
    }
    LinkDialog {
        id: linkReview
        objectName: "dosi.linkReview"

        onCopyRequested: target => Models.DesktopFiles.copyText(target)
    }
}
