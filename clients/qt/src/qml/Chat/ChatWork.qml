pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

// Render the collapsible work row from the first step so the user can inspect running steps.
Column {
    id: root

    required property var line
    required property Models.SessionChat chat
    required property Look look
    readonly property bool open: chat.opened.indexOf(line.id) >= 0

    signal held()
    signal linkActivated(string link)
    signal pictureOpened(string name)

    AbstractButton {
        id: header

        width: Math.min(implicitWidth, root.width)
        implicitWidth: headerRow.implicitWidth
        implicitHeight: Math.max(KodosiTheme.scaled(26), headerRow.implicitHeight + 6)
        hoverEnabled: true
        activeFocusOnTab: true
        objectName: "chat.work." + root.line.id
        Accessible.role: Accessible.Button
        Accessible.name: [root.line.summary || ""].concat((root.line.setbacks || []).map(setback => setback.words))
            .filter(words => words.length > 0).join(", ")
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
            color: "transparent"
            border.width: header.visualFocus ? 1.5 : 0
            border.color: root.look.accentStrong
        }
        contentItem: Item {
            Row {
                id: headerRow

                anchors.verticalCenter: parent.verticalCenter
                spacing: 6

                KIcon {
                    anchors.verticalCenter: parent.verticalCenter
                    width: KodosiTheme.scaled(15)
                    height: KodosiTheme.scaled(11)
                    name: root.line.icon || "tools"
                    color: root.look.inkFaint
                }
                PlainLabel {
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(implicitWidth, root.width - 96)
                    visible: text.length > 0
                    text: root.line.summary || ""
                    color: root.look.inkMuted
                    font.pixelSize: KodosiTheme.fontFootnote
                    wrapMode: Text.WordWrap
                    maximumLineCount: 2
                    elide: Text.ElideRight
                }
                Repeater {
                    model: root.line.setbacks || []

                    PlainLabel {
                        required property var modelData

                        anchors.verticalCenter: parent.verticalCenter
                        text: modelData.words
                        color: modelData.state === "failed" ? root.look.caution : root.look.inkFaint
                        font.pixelSize: KodosiTheme.fontFootnote
                    }
                }
                StatusSign {
                    anchors.verticalCenter: parent.verticalCenter
                    session: root.line.done ? { sign: "done", asks: true, signLabel: qsTr("Done") } : null
                    size: 11
                    look: root.look
                }
                KIcon {
                    anchors.verticalCenter: parent.verticalCenter
                    width: KodosiTheme.scaled(11)
                    height: KodosiTheme.scaled(11)
                    name: "chevron-right"
                    rotation: root.open ? 90 : 0
                    color: root.look.inkFaint

                    Behavior on rotation { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
                }
            }
        }
    }
    Column {
        width: root.width
        visible: root.open
        bottomPadding: 4

        Repeater {
            model: Models.KeyedList { values: root.open ? root.line.steps : [] }

            ChatStep {
                required property var modelData

                width: root.width
                step: modelData
                chat: root.chat
                look: root.look
                onHeld: root.held()
                onLinkActivated: link => root.linkActivated(link)
                onPictureOpened: name => root.pictureOpened(name)
            }
        }
    }
}
