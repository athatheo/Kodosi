pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Item {
    id: root

    required property var ask
    required property Models.SessionChat chat
    required property var session
    required property Look look
    property real room: 600
    readonly property string given: (chat.answers[ask.id] || {}).key || ""

    signal linkActivated(string link)
    signal terminalRequested()

    implicitHeight: Math.min(content.implicitHeight + 22, Math.max(76, room))
    objectName: "chat.ask." + ask.id
    Accessible.role: Accessible.Grouping
    Accessible.name: ask.kind === "terminal" ? qsTr("Answer in terminal") : ask.kind === "permission" ? ask.title || "" : ask.kind === "plan" ? qsTr("Plan") : ask.topics || ""

    Raised {
        anchors.fill: parent
        radius: KodosiTheme.radiusLg
        look: root.look
        fill: root.look.raised
        elevation: 2
    }
    // Wrapped actions must not displace the details of an approval.
    Flickable {
        id: viewport

        x: 12
        y: 11
        width: Math.max(0, parent.width - 24)
        height: Math.max(0, parent.height - 22)
        contentHeight: content.implicitHeight
        contentWidth: width
        interactive: contentHeight > height
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        layer.enabled: interactive && GraphicsInfo.api === GraphicsInfo.Software
        ScrollBar.vertical: KScrollBar {}

        Loader {
            id: content

            width: viewport.width
            sourceComponent: root.ask.kind === "terminal" ? terminal : root.ask.kind === "permission" ? permission
                : root.ask.kind === "question" ? question : plan
        }
    }

    Component {
        id: terminal

        KButton {
            text: qsTr("Answer in terminal")
            objectName: "chat.ask.terminal"
            terminalLook: root.look
            variant: KButton.Primary
            compact: true
            onClicked: root.terminalRequested()
        }
    }

    component Header: RowLayout {
        id: header

        property string sign: "hand"
        property var session: ({})
        property Look look: KodosiTheme.look
        default property alias title: holder.data

        spacing: 8

        AgentMark {
            size: 20
            program: header.session.program || ""
            account: header.session.programAccount ?? -1
            working: false
        }
        RowLayout {
            id: holder

            Layout.fillWidth: true
            spacing: 6
        }
        StatusSign {
            session: ({ sign: header.sign, asks: true, signLabel: header.sign === "question" ? qsTr("Needs your answer") : qsTr("Needs your approval") })
            size: 14
            look: header.look
        }
    }
    component AnswerKey: KButton {
        id: key

        property string answer: ""
        property var payload: ({ kind: answer })
        readonly property bool chosen: root.given.length > 0 && root.given === answer

        compact: true
        enabled: root.given.length === 0 || chosen
        scale: chosen || pressed ? 0.97 : 1
        Accessible.checked: chosen
        onVisualFocusChanged: if (visualFocus) viewport.positionViewAtChild(key, Flickable.Contain)
        onClicked: {
            if (root.given.length === 0)
                root.chat.answer(root.ask.version, payload)
        }
    }

    Component {
        id: permission

        ColumnLayout {
            id: permissionCard

            readonly property real detailRoom: root.room - 22 - 24 - keys.implicitHeight - 20
                - (helperRow.visible ? helperRow.implicitHeight + 10 : 0)
            readonly property real commandRoom: detailRoom >= 150 ? 140 : 56
            readonly property int lineRoom: detailRoom >= 16 * changeLine.height + 30 ? 14 : 4

            spacing: 10

            FontMetrics {
                id: changeLine

                font.family: "monospace"
                font.pixelSize: KodosiTheme.fontCaption
            }
            Header {
                Layout.fillWidth: true
                sign: "hand"
                session: root.session
                look: root.look

                KIcon {
                    Layout.preferredWidth: KodosiTheme.scaled(15)
                    Layout.preferredHeight: KodosiTheme.scaled(11)
                    Layout.alignment: Qt.AlignVCenter
                    name: root.ask.icon || "tools"
                    color: root.look.inkFaint
                }
                PlainLabel {
                    id: title

                    readonly property bool whole: (root.ask.whole || "").length > 0

                    Layout.fillWidth: true
                    text: whole ? root.ask.title || ""
                        : titleLetters.elidedText(root.ask.title || "", Qt.ElideMiddle, 3 * (width - titleLetters.maximumCharacterWidth))
                    color: root.look.ink
                    font.family: "monospace"
                    font.pixelSize: KodosiTheme.fontFootnote
                    wrapMode: whole ? Text.NoWrap : Text.WrapAnywhere
                    maximumLineCount: whole ? 1 : 3
                    elide: Text.ElideMiddle

                    FontMetrics {
                        id: titleLetters

                        font: title.font
                    }
                    ToolTip.visible: titleHover.hovered
                    ToolTip.text: root.ask.name || ""
                    ToolTip.delay: Tip.delay

                    HoverHandler { id: titleHover }
                }
            }
            RowLayout {
                id: helperRow

                visible: (root.ask.helper || "").length > 0
                spacing: 5

                KIcon {
                    Layout.preferredWidth: KodosiTheme.scaled(11)
                    Layout.preferredHeight: KodosiTheme.scaled(11)
                    name: "agents"
                    color: root.look.inkFaint
                }
                PlainLabel {
                    Layout.fillWidth: true
                    text: root.ask.helper || ""
                    color: root.look.inkFaint
                    font.pixelSize: KodosiTheme.fontCaption
                    elide: Text.ElideRight
                }
            }
            CodeWell {
                Layout.fillWidth: true
                visible: (root.ask.whole || "").length > 0
                code: root.ask.whole || ""
                most: permissionCard.commandRoom
                look: root.look
            }
            ChangeLines {
                Layout.fillWidth: true
                visible: (root.ask.lines || []).length > 0
                lines: (root.ask.lines || []).slice(0, permissionCard.lineRoom)
                more: (root.ask.lines || []).length > permissionCard.lineRoom
                look: root.look
            }
            Item {
                id: keys

                readonly property bool together: allow.implicitWidth + deny.implicitWidth + always.implicitWidth + 18 <= width

                Layout.fillWidth: true
                implicitHeight: together || !always.visible ? allow.implicitHeight : allow.implicitHeight * 2 + 6

                AnswerKey {
                    id: allow

                    terminalLook: root.look
                    answer: "allow"
                    variant: KButton.Primary
                    text: qsTr("Allow once")
                    objectName: "chat.ask.allow"
                }
                AnswerKey {
                    id: deny

                    x: allow.width + 6
                    terminalLook: root.look
                    answer: "deny"
                    text: qsTr("Deny")
                    objectName: "chat.ask.deny"
                }
                AnswerKey {
                    id: always

                    readonly property string label: root.ask.sessionOnly ? qsTr("Allow %1 for this session") : qsTr("Always %1")
                    readonly property var words: label.split("%1")

                    x: keys.together ? keys.width - width : 0
                    y: keys.together ? 0 : allow.height + 6
                    width: Math.min(implicitWidth, keys.width)
                    implicitWidth: offerBox.implicitWidth + leftPadding + rightPadding
                    visible: (root.ask.always || "").length > 0
                    terminalLook: root.look
                    answer: "always"
                    text: label.arg(root.ask.always || "")
                    objectName: "chat.ask.always"
                    ToolTip.visible: hovered
                    ToolTip.text: text
                    ToolTip.delay: Tip.delay

                    contentItem: Item {
                        id: offerBox

                        readonly property real gap: /\s$/.test(always.words[0]) || /^\s/.test(always.words[1] || "") ? space.advanceWidth : 0

                        implicitWidth: lead.implicitWidth + offerWhole.advanceWidth + tail.implicitWidth
                            + (lead.visible ? gap : 0) + (tail.visible ? gap : 0) + 2
                        implicitHeight: lead.implicitHeight

                        Row {
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: offerBox.gap

                            Text {
                                id: lead

                                visible: text.length > 0
                                text: always.words[0].trim()
                                color: always.foreground
                                font.family: KodosiTheme.fontFamily
                                font.pixelSize: KodosiTheme.fontFootnote
                                font.weight: Font.DemiBold
                            }
                            Text {
                                id: offer

                                anchors.baseline: lead.baseline
                                width: Math.max(0, Math.min(offerWhole.advanceWidth + 2, offerBox.width - offerBox.implicitWidth
                                    + offerWhole.advanceWidth + 2))
                                text: root.ask.always || ""
                                textFormat: Text.PlainText
                                elide: Text.ElideMiddle
                                color: root.ask.alwaysCode ? root.look.inkMuted : always.foreground
                                font: root.ask.alwaysCode ? Qt.font({ family: "monospace", pixelSize: KodosiTheme.fontFootnote })
                                    : Qt.font({ family: KodosiTheme.fontFamily, pixelSize: KodosiTheme.fontFootnote, weight: Font.DemiBold })
                            }
                            Text {
                                id: tail

                                anchors.baseline: lead.baseline
                                visible: text.length > 0
                                text: always.words.length > 1 ? always.words[1].trim() : ""
                                color: always.foreground
                                font.family: KodosiTheme.fontFamily
                                font.pixelSize: KodosiTheme.fontFootnote
                                font.weight: Font.DemiBold
                            }
                        }
                        TextMetrics {
                            id: offerWhole

                            font: offer.font
                            text: offer.text
                        }
                        TextMetrics {
                            id: space

                            font: lead.font
                            text: " "
                        }
                    }
                }
            }
        }
    }

    Component {
        id: question

        ColumnLayout {
            id: card

            readonly property var picked: root.chat.picks
            readonly property var sent: (root.chat.answers[root.ask.id] || {}).answers || null
            readonly property var questions: root.ask.questions || []
            readonly property bool markRequired: questions.some(entry => entry.optional)
            readonly property bool complete: questions.every((entry, index) => entry.optional || (picked[index] || []).some(value => value.trim().length > 0))

            function choose(label: string, index: int): void {
                if (root.ask.direct) {
                    root.chat.answer(root.ask.version, { kind: "answers", answers: [[label]] })
                    return
                }
                let chosen = (picked[index] || []).slice()
                if (questions[index].multiple) {
                    const at = chosen.indexOf(label)
                    if (at >= 0)
                        chosen.splice(at, 1)
                    else
                        chosen.push(label)
                } else {
                    chosen = questions[index].optional && chosen.includes(label) ? [] : [label]
                }
                root.chat.pick(root.ask.version, index, chosen)
            }

            spacing: 10

            Header {
                Layout.fillWidth: true
                sign: "question"
                session: root.session
                look: root.look

                PlainLabel {
                    Layout.fillWidth: true
                    visible: text.length > 0
                    text: root.ask.topics || ""
                    color: root.look.ink
                    font.weight: Font.DemiBold
                    elide: Text.ElideRight
                }
            }
            Flickable {
                id: topics

                Layout.fillWidth: true
                Layout.preferredHeight: Math.min(list.implicitHeight, Math.max(120, root.room - 110))
                contentHeight: list.implicitHeight
                boundsBehavior: Flickable.StopAtBounds
                clip: contentHeight > height
                ScrollBar.vertical: KScrollBar {}

                Column {
                    id: list

                    width: parent.width
                    spacing: 14

                    Repeater {
                        model: card.questions

                        Column {
                            id: asked

                            required property var modelData
                            required property int index
                            readonly property var chosen: card.sent ? card.sent[index] || [] : card.picked[index] || []
                            readonly property string label: modelData.question + (card.markRequired && !modelData.optional ? " *" : "")

                            width: list.width
                            spacing: 8

                            KReadOnlyText {
                                width: parent.width
                                text: asked.label
                                color: root.look.ink
                                selectionColor: root.look.accent
                            }
                            Loader {
                                width: parent.width
                                active: !root.ask.direct && asked.modelData.options.length === 0
                                visible: active

                                sourceComponent: KTextField {
                                    id: field

                                    function reveal(): void {
                                        if (activeFocus) {
                                            topics.positionViewAtChild(field, Flickable.Contain)
                                            viewport.positionViewAtChild(field, Flickable.Contain)
                                        }
                                    }

                                    enabled: !card.sent
                                    objectName: "chat.ask.field." + asked.index
                                    text: asked.chosen[0] || ""
                                    Accessible.name: asked.label
                                    onTextEdited: root.chat.pick(root.ask.version, asked.index, [text])
                                    onActiveFocusChanged: reveal()

                                    Connections {
                                        target: viewport
                                        enabled: field.activeFocus

                                        function onHeightChanged(): void {
                                            Qt.callLater(field.reveal)
                                        }
                                        function onWidthChanged(): void {
                                            Qt.callLater(field.reveal)
                                        }
                                    }
                                }
                            }
                            Item {
                                width: parent.width
                                visible: asked.modelData.options.length > 0
                                implicitHeight: options.implicitHeight + 6

                                Well {
                                    anchors.fill: parent
                                    radius: KodosiTheme.radiusMd
                                    look: root.look
                                }
                                Column {
                                    id: options

                                    x: 3
                                    y: 3
                                    width: parent.width - 6
                                    spacing: 2

                                    Repeater {
                                        model: asked.modelData.options

                                        AbstractButton {
                                            id: option

                                            required property var modelData
                                            readonly property bool on: asked.chosen.indexOf(modelData.label) >= 0

                                            width: options.width
                                            implicitHeight: Math.max(28, optionText.implicitHeight + 14)
                                            hoverEnabled: true
                                            activeFocusOnTab: true
                                            enabled: !card.sent || on
                                            scale: pressed ? 0.98 : 1
                                            objectName: "chat.ask.option." + modelData.label
                                            Accessible.role: asked.modelData.multiple ? Accessible.CheckBox : Accessible.RadioButton
                                            Accessible.name: modelData.label
                                            Accessible.description: modelData.description
                                            Accessible.checked: on
                                            onVisualFocusChanged: {
                                                if (visualFocus) {
                                                    topics.positionViewAtChild(option, Flickable.Contain)
                                                    viewport.positionViewAtChild(option, Flickable.Contain)
                                                }
                                            }
                                            onClicked: {
                                                if (!card.sent)
                                                    card.choose(modelData.label, asked.index)
                                            }

                                            Behavior on scale { NumberAnimation { duration: KodosiTheme.motionHover; easing.type: Easing.OutCubic } }

                                            background: Item {
                                                Raised {
                                                    anchors.fill: parent
                                                    radius: KodosiTheme.radiusMd - 3
                                                    look: root.look
                                                    fill: root.look.raised
                                                    opacity: option.on ? 1 : 0
                                                    visible: opacity > 0

                                                    Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionSnappy } }
                                                }
                                                Rectangle {
                                                    anchors.fill: parent
                                                    radius: KodosiTheme.radiusMd - 3
                                                    color: KodosiTheme.alpha(root.look.ink, option.hovered && !option.on && !card.sent ? 0.05 : 0)
                                                    border.width: option.visualFocus ? 1.5 : 0
                                                    border.color: root.look.accentStrong
                                                }
                                            }
                                            contentItem: Item {
                                                Column {
                                                    id: optionText

                                                    x: 11
                                                    anchors.verticalCenter: parent.verticalCenter
                                                    width: parent.width - 22 - (asked.modelData.multiple ? 20 : 0)
                                                    spacing: 2

                                                    PlainLabel {
                                                        width: parent.width
                                                        text: option.modelData.label
                                                        color: option.on ? root.look.ink : root.look.inkMuted
                                                        font.weight: Font.DemiBold
                                                        wrapMode: Text.WordWrap
                                                    }
                                                    PlainLabel {
                                                        width: parent.width
                                                        visible: text.length > 0
                                                        text: option.modelData.description
                                                        color: root.look.inkFaint
                                                        font.pixelSize: KodosiTheme.fontFootnote
                                                        wrapMode: Text.WordWrap
                                                        maximumLineCount: 3
                                                        elide: Text.ElideRight
                                                    }
                                                }
                                                KIcon {
                                                    anchors.right: parent.right
                                                    anchors.rightMargin: 8
                                                    anchors.verticalCenter: parent.verticalCenter
                                                    visible: asked.modelData.multiple
                                                    width: 16
                                                    height: 16
                                                    name: option.on ? "done" : "circle"
                                                    solid: option.on
                                                    color: option.on ? root.look.accent : root.look.inkFaint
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
            KButton {
                visible: !root.ask.direct
                compact: true
                variant: KButton.Primary
                terminalLook: root.look
                text: qsTr("Send")
                enabled: !card.sent && card.complete
                objectName: "chat.ask.send"
                onVisualFocusChanged: if (visualFocus) viewport.positionViewAtChild(this, Flickable.Contain)
                onClicked: root.chat.answer(root.ask.version, { kind: "answers", answers: card.questions.map((entry, index) => card.picked[index] || []) })
            }
        }
    }

    Component {
        id: plan

        ColumnLayout {
            spacing: 10

            Header {
                Layout.fillWidth: true
                sign: "hand"
                session: root.session
                look: root.look

                KIcon {
                    Layout.preferredWidth: KodosiTheme.scaled(15)
                    Layout.preferredHeight: KodosiTheme.scaled(11)
                    name: "tasks"
                    color: root.look.inkFaint
                }
                PlainLabel {
                    Layout.fillWidth: true
                    text: qsTr("Plan")
                    color: root.look.ink
                    font.weight: Font.DemiBold
                }
            }
            Item {
                readonly property real most: Math.min(260, Math.max(96, root.room - 130))

                Layout.fillWidth: true
                Layout.preferredHeight: Math.min(prose.implicitHeight + 24, most)
                visible: (root.ask.blocks || []).length > 0

                Rectangle {
                    anchors.fill: parent
                    radius: KodosiTheme.radiusMd
                    color: root.look.surface
                }
                Flickable {
                    anchors.fill: parent
                    contentHeight: prose.implicitHeight + 24
                    boundsBehavior: Flickable.StopAtBounds
                    clip: true
                    ScrollBar.vertical: KScrollBar {}

                    AgentProse {
                        id: prose

                        x: 12
                        y: 12
                        width: parent.width - 24
                        blocks: root.ask.blocks || []
                        look: root.look
                        onLinkActivated: link => root.linkActivated(link)
                    }
                }
            }
            Flow {
                Layout.fillWidth: true
                spacing: 6

                Repeater {
                    model: root.ask.choices || []

                    AnswerKey {
                        required property var modelData
                        required property int index

                        terminalLook: root.look
                        answer: "plan." + modelData.choice
                        payload: ({ kind: "plan", choice: modelData.choice })
                        variant: index === 0 ? KButton.Primary : KButton.Secondary
                        text: modelData.label
                        objectName: "chat.ask.plan." + modelData.choice
                    }
                }
                AnswerKey {
                    terminalLook: root.look
                    answer: "deny"
                    text: qsTr("Keep planning")
                    objectName: "chat.ask.deny"
                }
            }
        }
    }
}
