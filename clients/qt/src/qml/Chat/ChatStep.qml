pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

Column {
    id: root

    required property var step
    required property Models.SessionChat chat
    required property Look look
    readonly property var detail: step.detail || ({})
    readonly property bool open: step.opens === true && chat.opened.indexOf(step.id) >= 0

    signal held()
    signal linkActivated(string link)
    signal pictureOpened(string name)

    spacing: 4

    AbstractButton {
        id: line

        width: root.width
        implicitHeight: KodosiTheme.scaled(24)
        hoverEnabled: true
        activeFocusOnTab: root.step.opens === true
        objectName: "chat.step." + root.step.id
        Accessible.role: root.step.opens ? Accessible.Button : Accessible.StaticText
        Accessible.name: [root.step.words, sign.label || stateWords.text].filter(Boolean).join(", ")
        ToolTip.visible: hovered && (root.step.target || "").length > 0
        ToolTip.text: root.step.target || ""
        ToolTip.delay: Tip.delay
        onClicked: {
            if (!root.step.opens)
                return
            root.held()
            root.chat.toggle(root.step.id)
        }

        background: Rectangle {
            radius: KodosiTheme.radiusXs
            color: "transparent"
            border.width: line.visualFocus ? 1.5 : 0
            border.color: root.look.accentStrong
        }
        contentItem: Item {
            Rectangle {
                anchors.verticalCenter: parent.verticalCenter
                x: -26
                width: KodosiTheme.scaled(24)
                height: KodosiTheme.scaled(24)
                radius: KodosiTheme.radiusXs + 2
                color: root.look.surface

                Raised {
                    anchors.centerIn: parent
                    width: KodosiTheme.scaled(20)
                    height: KodosiTheme.scaled(20)
                    radius: KodosiTheme.radiusXs
                    look: root.look
                    fill: root.look.raised

                    ChatWorkSign {
                        id: sign
                        anchors.centerIn: parent
                        mark: root.step.indicator || ""
                        glyph: root.step.icon || "tools"
                        size: 10
                        look: root.look
                    }
                }
            }
            Row {
                anchors.verticalCenter: parent.verticalCenter
                width: parent.width
                spacing: 7

                PlainLabel {
                    id: words

                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.max(0, root.width - (stateWords.visible ? stateWords.implicitWidth + 7 : 0)
                        - (failDot.visible ? failDot.width + 7 : 0) - (chevron.visible ? chevron.width + 7 : 0))
                    text: root.step.words || ""
                    color: root.step.open || sign.mark === "failed" ? root.look.ink : root.look.inkMuted
                    font: root.step.mono ? Qt.font({ family: "monospace", pixelSize: KodosiTheme.fontCaption }) : Qt.font({ family: KodosiTheme.fontFamily, pixelSize: KodosiTheme.fontFootnote })
                    elide: Text.ElideMiddle
                }
                PlainLabel {
                    id: stateWords
                    anchors.verticalCenter: parent.verticalCenter
                    visible: text.length > 0 && !sign.mark
                    text: root.step.state === "denied" ? qsTr("denied") : root.step.state === "stopped" ? qsTr("stopped") : ""
                    color: root.look.inkFaint
                    font.pixelSize: KodosiTheme.fontCaption
                }
                Rectangle {
                    id: failDot
                    anchors.verticalCenter: parent.verticalCenter
                    visible: sign.mark === "failed"
                    width: 6
                    height: 6
                    radius: 3
                    color: root.look.caution
                }
                KIcon {
                    id: chevron

                    anchors.verticalCenter: parent.verticalCenter
                    visible: root.step.opens === true
                    width: KodosiTheme.scaled(10)
                    height: KodosiTheme.scaled(10)
                    name: "disclosure"
                    rotation: root.open ? 90 : 0
                    color: root.look.inkFaint

                    Behavior on rotation { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
                }
            }
        }
    }
    Loader {
        x: 21
        width: root.width - 21
        active: root.open
        visible: active
        sourceComponent: root.detail.kind === "command" ? command
            : root.detail.kind === "change" ? change
            : root.detail.kind === "output" ? output
            : root.detail.kind === "mcp" ? mcp
            : root.detail.kind === "question" ? question
            : root.detail.kind === "plan" ? plan
            : root.detail.kind === "agent" ? helper : null

        Component {
            id: command

            Column {
                bottomPadding: 6
                spacing: 6

                CodeWell {
                    width: parent.width
                    visible: root.detail.code === true
                    code: root.detail.command || ""
                    output: root.detail.output || ""
                    look: root.look
                }
                Row {
                    visible: root.detail.background === true
                    spacing: 5

                    KIcon {
                        anchors.verticalCenter: parent.verticalCenter
                        width: KodosiTheme.scaled(11)
                        height: KodosiTheme.scaled(11)
                        name: "sync"
                        color: root.look.inkFaint
                    }
                    PlainLabel {
                        text: qsTr("in the background")
                        color: root.look.inkFaint
                        font.pixelSize: KodosiTheme.fontCaption
                    }
                }
            }
        }
        Component {
            id: change

            Column {
                bottomPadding: 6
                spacing: 8

                Repeater {
                    model: (root.detail.files && root.detail.files.length > 1) ? root.detail.files : [root.detail]

                    Column {
                        id: fileBlock
                        required property var modelData
                        width: parent ? parent.width : 0
                        spacing: 4

                        Row {
                            spacing: 6
                            ToolTip.visible: changeHover.hovered
                            ToolTip.text: fileBlock.modelData.path || ""
                            ToolTip.delay: Tip.delay

                            HoverHandler { id: changeHover }
                            PlainLabel {
                                text: fileBlock.modelData.name || ""
                                color: root.look.inkMuted
                                font.family: "monospace"
                                font.pixelSize: KodosiTheme.fontCaption
                            }
                            PlainLabel {
                                text: "+" + (fileBlock.modelData.added ?? 0)
                                color: root.look.ready
                                font.family: "monospace"
                                font.pixelSize: KodosiTheme.fontCaption
                            }
                            PlainLabel {
                                text: "−" + (fileBlock.modelData.removed ?? 0)
                                color: root.look.danger
                                font.family: "monospace"
                                font.pixelSize: KodosiTheme.fontCaption
                            }
                        }
                        ChangeLines {
                            width: parent.width
                            lines: fileBlock.modelData.lines || []
                            more: fileBlock.modelData.more === true
                            look: root.look
                        }
                    }
                }
            }
        }
        Component {
            id: output

            Item {
                implicitHeight: well.implicitHeight + 6

                CodeWell {
                    id: well

                    width: parent.width
                    output: root.detail.text || ""
                    look: root.look
                }
            }
        }
        Component {
            id: mcp

            Column {
                bottomPadding: 6
                spacing: 4

                PlainLabel {
                    width: parent.width
                    text: [root.detail.server, root.detail.tool].filter(Boolean).join(" / ")
                        + (root.detail.duration ? "  " + root.detail.duration
                            : root.detail.ms == null ? "" : "  " + qsTr("%1 ms").arg(root.detail.ms))
                    color: root.look.ink
                    font.family: "monospace"
                    font.pixelSize: KodosiTheme.fontCaption
                    wrapMode: Text.Wrap
                }
                Repeater {
                    model: [{ label: qsTr("Input"), words: root.detail.input, danger: false },
                        { label: qsTr("Output"), words: root.detail.output, danger: false },
                        { label: qsTr("Error"), words: root.detail.error, danger: true }].filter(field => field.words)

                    Column {
                        id: field

                        required property var modelData
                        width: parent.width
                        spacing: 3

                        PlainLabel {
                            text: field.modelData.label
                            color: field.modelData.danger ? root.look.danger : root.look.inkMuted
                            font.pixelSize: KodosiTheme.fontCaption
                        }
                        Loader {
                            width: parent.width
                            sourceComponent: field.modelData.danger ? errorWords : wellWords
                            Component {
                                id: errorWords
                                KReadOnlyText {
                                    width: parent.width
                                    text: field.modelData.words
                                    color: root.look.danger
                                    font.pixelSize: KodosiTheme.fontFootnote
                                    selectionColor: root.look.accent
                                }
                            }
                            Component {
                                id: wellWords
                                CodeWell {
                                    width: parent.width
                                    code: field.modelData.words
                                    look: root.look
                                }
                            }
                        }
                    }
                }
            }
        }
        Component {
            id: question

            Column {
                bottomPadding: 6
                spacing: 6

                Repeater {
                    model: root.detail.pairs || []

                    Column {
                        id: pair

                        required property var modelData

                        width: parent.width
                        spacing: 2

                        KReadOnlyText {
                            width: parent.width
                            text: pair.modelData.question
                            color: root.look.inkMuted
                            font.pixelSize: KodosiTheme.fontFootnote
                            selectionColor: root.look.accent
                        }
                        KReadOnlyText {
                            width: parent.width
                            visible: text.length > 0
                            text: pair.modelData.answer
                            color: root.look.ink
                            font.pixelSize: KodosiTheme.fontFootnote
                            font.weight: Font.DemiBold
                            selectionColor: root.look.accent
                        }
                    }
                }
            }
        }
        Component {
            id: plan

            Item {
                implicitHeight: planProse.implicitHeight + 30

                Raised {
                    width: parent.width
                    height: parent.height - 6
                    radius: KodosiTheme.radiusLg
                    look: root.look
                    fill: root.look.raised
                }
                AgentProse {
                    id: planProse

                    x: 12
                    y: 12
                    width: parent.width - 24
                    blocks: root.detail.blocks || []
                    look: root.look
                    onLinkActivated: link => root.linkActivated(link)
                }
            }
        }
        Component {
            id: helper

            Column {
                bottomPadding: 6
                spacing: 4

                Row {
                    visible: root.detail.steps > 0 || !(root.detail.children || []).length
                    spacing: 6

                    PlainLabel {
                        visible: text.length > 0
                        text: root.detail.name || ""
                        color: root.look.ink
                        font.pixelSize: KodosiTheme.fontFootnote
                        font.weight: Font.DemiBold
                    }
                    PlainLabel {
                        text: qsTr("%n steps", "", root.detail.steps ?? 0)
                        color: root.look.inkFaint
                        font.pixelSize: KodosiTheme.fontCaption
                    }
                }
                Row {
                    visible: (root.detail.doing || "").length > 0
                    width: parent.width
                    spacing: 6

                    KIcon {
                        anchors.verticalCenter: parent.verticalCenter
                        width: KodosiTheme.scaled(15)
                        height: KodosiTheme.scaled(11)
                        name: root.detail.doingIcon || "tools"
                        color: root.look.inkFaint
                    }
                    PlainLabel {
                        width: parent.width - 21
                        text: root.detail.doing || ""
                        color: root.look.inkMuted
                        font.family: "monospace"
                        font.pixelSize: KodosiTheme.fontCaption
                        elide: Text.ElideMiddle
                    }
                }
                Text {
                    width: parent.width
                    visible: (root.detail.said || "").length > 0
                    text: Prose.styled(root.detail.said || "", root.look)
                    textFormat: Text.RichText
                    wrapMode: Text.Wrap
                    maximumLineCount: 6
                    elide: Text.ElideRight
                    color: root.look.inkMuted
                    linkColor: root.look.accentStrong
                    font.family: KodosiTheme.fontFamily
                    font.pixelSize: KodosiTheme.fontFootnote
                    onLinkActivated: link => root.linkActivated(link)
                }
                Repeater {
                    model: root.detail.children || []

                    Column {
                        id: child

                        required property var modelData
                        width: parent.width
                        spacing: 2

                        PlainLabel {
                            width: parent.width
                            text: [child.modelData.name || child.modelData.id, child.modelData.model,
                                ({ preparing: qsTr("Preparing"), asking: qsTr("Needs your answer"), running: qsTr("Running"),
                                    done: qsTr("Done"), failed: qsTr("Failed"), denied: qsTr("denied"),
                                    stopped: qsTr("stopped") })[child.modelData.state]].filter(Boolean).join("  ")
                            color: root.look.ink
                            font.pixelSize: KodosiTheme.fontFootnote
                            wrapMode: Text.Wrap
                        }
                        KReadOnlyText {
                            width: parent.width
                            visible: text.length > 0
                            text: child.modelData.text || ""
                            color: root.look.inkMuted
                            font.pixelSize: KodosiTheme.fontCaption
                            selectionColor: root.look.accent
                        }
                    }
                }
            }
        }
    }
    Loader {
        x: 21
        active: root.open && (root.step.pictures || []).length > 0
        visible: active
        sourceComponent: ChatPictures {
            bottomPadding: 6
            chat: root.chat
            pictures: root.step.pictures
            kind: "step"
            room: root.width - 21
            look: root.look
            onOpened: name => root.pictureOpened(name)
        }
    }
}
