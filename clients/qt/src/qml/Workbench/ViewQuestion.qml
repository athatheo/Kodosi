pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

KDialog {
    id: root

    property string agent: ""
    property bool chat: false
    property bool litChat: false
    readonly property bool keysOnChoices: terminalChoice.activeFocus || chatChoice.activeFocus

    signal chosen(bool chat, bool always)

    function choose(chat: bool): void {
        if (settling.running)
            return
        const always = alwaysSwitch.checked
        close()
        chosen(chat, always)
    }

    title: qsTr("Terminal or chat?")
    standardButtons: Dialog.Cancel
    objectName: "launcher.question"
    onAboutToShow: {
        litChat = chat
        alwaysSwitch.checked = true
    }
    onOpened: {
        settling.restart()
        const lit = litChat ? chatChoice : terminalChoice
        lit.forceActiveFocus()
    }

    // A Return meant for the prompt a moment ago, such as a second press, does not answer.
    Timer {
        id: settling
        interval: 400
    }

    component Choice: AbstractButton {
        id: choice

        property string detail: ""
        property string iconName: ""
        property color tint: KodosiTheme.accent
        property bool lit: false
        property bool showsReturn: false

        signal answered

        leftPadding: 11
        rightPadding: 11
        topPadding: 9
        bottomPadding: 9
        hoverEnabled: true
        activeFocusOnTab: true
        scale: pressed ? 0.98 : 1
        Accessible.id: objectName
        Accessible.name: text
        Accessible.description: detail
        Keys.onPressed: event => {
            event.accepted = event.isAutoRepeat
        }
        Keys.onReturnPressed: event => {
            if (!event.isAutoRepeat)
                choice.answered()
        }
        Keys.onEnterPressed: event => {
            if (!event.isAutoRepeat)
                choice.answered()
        }

        Behavior on scale { NumberAnimation { duration: KodosiTheme.motionHover; easing.type: Easing.OutCubic } }

        background: Item {
            Raised {
                anchors.fill: parent
                visible: choice.lit
                radius: KodosiTheme.radiusSm
            }
            Rectangle {
                anchors.fill: parent
                radius: KodosiTheme.radiusSm
                color: "transparent"
                border.width: choice.visualFocus ? 1.5 : 0
                border.color: KodosiTheme.accentStrong
            }
        }
        contentItem: Column {
            spacing: 5

            RowLayout {
                width: parent.width
                spacing: 7

                KIcon {
                    Layout.preferredWidth: KodosiTheme.scaled(13)
                    Layout.preferredHeight: KodosiTheme.scaled(13)
                    name: choice.iconName
                    color: choice.lit ? choice.tint : KodosiTheme.inkFaint
                    strokeWidth: 2

                    Behavior on color { ColorAnimation { duration: KodosiTheme.motionHover } }
                }
                PlainLabel {
                    Layout.fillWidth: true
                    text: choice.text
                    color: choice.lit ? KodosiTheme.ink : KodosiTheme.inkMuted
                    font.weight: Font.DemiBold
                    elide: Text.ElideRight
                }
                KIcon {
                    Layout.preferredWidth: KodosiTheme.scaled(11)
                    Layout.preferredHeight: KodosiTheme.scaled(11)
                    opacity: choice.lit && choice.showsReturn ? 1 : 0
                    name: "return"
                    color: KodosiTheme.inkFaint
                    strokeWidth: 2.2
                }
            }
            PlainLabel {
                width: parent.width
                text: choice.detail
                color: choice.lit ? KodosiTheme.inkMuted : KodosiTheme.inkFaint
                font.pixelSize: KodosiTheme.fontFootnote
                wrapMode: Text.WordWrap
            }
        }
    }

    Column {
        width: 380
        spacing: 14

        PlainLabel {
            width: parent.width
            text: qsTr("Choose how %1 opens.").arg(Models.DesktopSettings.agentLabel(root.agent))
            color: KodosiTheme.inkMuted
            wrapMode: Text.WordWrap
        }
        Well {
            width: parent.width
            height: choices.height + 6
            radius: KodosiTheme.radiusMd

            Row {
                id: choices

                readonly property real tallest: Math.max(terminalChoice.implicitHeight, chatChoice.implicitHeight)

                x: 3
                y: 3
                width: parent.width - 6
                height: tallest
                spacing: 3
                Keys.onLeftPressed: terminalChoice.forceActiveFocus(Qt.TabFocusReason)
                Keys.onRightPressed: chatChoice.forceActiveFocus(Qt.TabFocusReason)

                Choice {
                    id: terminalChoice

                    width: (choices.width - choices.spacing) / 2
                    height: choices.tallest
                    text: qsTr("Terminal")
                    detail: qsTr("Its own app shows first. You can switch to its chat at any time.")
                    iconName: "terminal"
                    tint: Identity.kindTint(root.agent)
                    lit: !root.litChat
                    showsReturn: root.keysOnChoices
                    objectName: "launcher.question.terminal"
                    onHoveredChanged: {
                        if (hovered)
                            root.litChat = false
                    }
                    onActiveFocusChanged: {
                        if (activeFocus)
                            root.litChat = false
                    }
                    onClicked: root.choose(false)
                    onAnswered: root.choose(root.litChat)
                }
                Choice {
                    id: chatChoice

                    width: (choices.width - choices.spacing) / 2
                    height: choices.tallest
                    text: qsTr("Chat")
                    detail: qsTr("Its chat shows first. Its own app keeps running in the terminal.")
                    iconName: "chat"
                    tint: Identity.kindTint(root.agent)
                    lit: root.litChat
                    showsReturn: root.keysOnChoices
                    objectName: "launcher.question.chat"
                    onHoveredChanged: {
                        if (hovered)
                            root.litChat = true
                    }
                    onActiveFocusChanged: {
                        if (activeFocus)
                            root.litChat = true
                    }
                    onClicked: root.choose(true)
                    onAnswered: root.choose(root.litChat)
                }
            }
        }
        RowLayout {
            width: parent.width
            spacing: 10

            PlainLabel {
                Layout.fillWidth: true
                text: qsTr("Make this my default for every agent")
                wrapMode: Text.WordWrap

                TapHandler {
                    onTapped: alwaysSwitch.toggle()
                }
            }
            KSwitch {
                id: alwaysSwitch

                checked: true
                objectName: "launcher.question.always"
                Accessible.id: objectName
                Accessible.name: qsTr("Make this my default for every agent")
            }
        }
        PlainLabel {
            width: parent.width
            text: qsTr("You can change it later in Settings.")
            color: KodosiTheme.inkFaint
            font.pixelSize: KodosiTheme.fontCaption
            wrapMode: Text.WordWrap
        }
    }
}
