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
    readonly property var details: Models.Dosi.details
    readonly property var rows: Models.Dosi.rows
    readonly property bool thinkingStarts: rows.length === 0 || rows[rows.length - 1].kind === "person"

    signal settingsRequested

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
        if (root.following)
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
            if (Models.Dosi.empty)
                root.following = true
            root.think()
        }

        target: Models.Dosi
    }
    Timer {
        id: thinkingDelay
        interval: 600
        onTriggered: root.thinking = Models.Dosi.pending
    }
    Component.onCompleted: think()

    ListView {
        id: list

        anchors.fill: parent
        clip: true
        topMargin: Math.max(10, height - contentHeight - bottomMargin)
        bottomMargin: 8
        leftMargin: 14
        rightMargin: 14
        boundsBehavior: Flickable.StopAtBounds
        model: Models.KeyedList { values: Models.Dosi.rows }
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
            if (atYEnd)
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
            readonly property var row: modelData
            readonly property string kind: row.kind || ""
            readonly property real gap: kind === "divider" ? 14 : kind === "person" ? 12 : row.starts ? 12 : 6

            width: ListView.view.width - 28
            height: gap + body.height
            transformOrigin: Item.Bottom
            ListView.onAdd: arrive.restart()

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
                            text: qsTr("Waiting for %1").arg(entry.row.waiting || "")
                            color: KodosiTheme.inkFaint
                            font.pixelSize: KodosiTheme.fontFootnote
                        }
                        KIconButton {
                            anchors.verticalCenter: parent.verticalCenter
                            glyph: "close"
                            size: 20
                            objectName: "dosi.waiting.remove"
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
                            : entry.kind === "reasoning" ? thoughtView
                            : entry.kind === "tool" || entry.kind === "tools" ? stepsView
                            : entry.kind === "question" ? questionView : noticeView
                    }
                }
            }
            Component {
                id: proseView
                AgentProse {
                    blocks: Models.Markdown.blocks(entry.row.text || "")
                    live: entry.row.live === true
                    onLinkActivated: link => linkReview.follow(link, entry.row.computer || "")
                }
            }
            Component {
                id: thoughtView
                Column {
                    id: thinking

                    property bool open: false

                    spacing: 5

                    AbstractButton {
                        id: toggle
                        implicitWidth: toggleRow.implicitWidth
                        implicitHeight: KodosiTheme.scaled(18)
                        enabled: (entry.row.text || "").length > 0
                        onClicked: thinking.open = !thinking.open

                        contentItem: Row {
                            id: toggleRow
                            spacing: 6

                            KIcon {
                                anchors.verticalCenter: parent.verticalCenter
                                width: KodosiTheme.scaled(10)
                                height: KodosiTheme.scaled(10)
                                name: "disclosure"
                                rotation: thinking.open ? 90 : 0
                                color: KodosiTheme.inkFaint

                                Behavior on rotation { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
                            }
                            ShimmerText {
                                anchors.verticalCenter: parent.verticalCenter
                                text: entry.row.live ? qsTr("thinking")
                                    : entry.row.seconds >= 0 ? qsTr("thought for %1s").arg(entry.row.seconds) : qsTr("thought")
                                color: KodosiTheme.inkFaint
                                font.family: "monospace"
                                font.pixelSize: KodosiTheme.fontCaption
                            }
                        }
                    }
                    Item {
                        visible: thinking.open
                        width: thinking.width
                        height: thoughtText.implicitHeight

                        Rectangle {
                            x: 4
                            width: 1
                            height: parent.height
                            color: KodosiTheme.lifted
                        }
                        KReadOnlyText {
                            id: thoughtText
                            x: 16
                            width: parent.width - 16
                            text: entry.row.text || ""
                            color: KodosiTheme.inkFaint
                            font.pixelSize: KodosiTheme.fontFootnote
                        }
                    }
                }
            }
            Component {
                id: stepsView
                DosiSteps {
                    row: entry.row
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

                    height: stopped ? KodosiTheme.scaled(18) : card.height

                    Rectangle {
                        visible: parent.stopped
                        width: stoppedLabel.implicitWidth + 16
                        height: KodosiTheme.scaled(18)
                        radius: height / 2
                        color: KodosiTheme.alpha(KodosiTheme.ink, 0.06)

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
                                visible: entry.row.tone === "signIn"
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
