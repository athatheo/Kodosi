pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

Row {
    id: root

    required property string sessionId
    required property real room
    readonly property var question: Models.DesktopState.dosiOn ? Models.Dosi.terminalQuestions[sessionId] || null : null
    readonly property bool brief: !!question && question.multiple !== true && question.options.length <= 3
        && question.options.every(option => option.length <= 12)
    readonly property real optionsWidth: face.implicitWidth + spacing + options.implicitWidth
    readonly property real answerWidth: face.implicitWidth + spacing + answer.implicitWidth
    readonly property real widest: brief ? optionsWidth : answerWidth
    readonly property real narrowest: faceKey.implicitWidth
    readonly property string form: brief && room >= optionsWidth ? "options" : room >= answerWidth ? "answer" : "face"

    spacing: 4
    visible: opacity > 0
    opacity: question ? 1 : 0
    scale: question ? 1 : 0.9
    Accessible.role: Accessible.Grouping
    Accessible.name: question ? question.question : ""

    Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionSnappy } }
    Behavior on scale { NumberAnimation { duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot } }

    DosiFace {
        id: face

        anchors.verticalCenter: parent.verticalCenter
        visible: root.form !== "face"
        size: 16
        mood: "asking"

        HoverHandler { id: faceHover }
        ToolTip.visible: faceHover.hovered
        ToolTip.text: root.question ? root.question.question : ""
        ToolTip.delay: Tip.delay
    }
    KButton {
        id: answer

        anchors.verticalCenter: parent.verticalCenter
        visible: !!root.question && root.form === "answer"
        compact: true
        variant: KButton.Tinted
        text: qsTr("Answer")
        onClicked: Models.DesktopState.openDosi()
    }
    Row {
        id: options

        anchors.verticalCenter: parent.verticalCenter
        visible: root.form === "options"
        spacing: root.spacing

        Repeater {
            model: root.brief ? root.question.options : []

            KButton {
                required property string modelData

                anchors.verticalCenter: parent.verticalCenter
                compact: true
                text: modelData
                objectName: "dosi.keys." + modelData
                Accessible.id: objectName
                onClicked: Models.Dosi.answer(root.question.item, [modelData])
            }
        }
    }
    AbstractButton {
        id: faceKey

        anchors.verticalCenter: parent.verticalCenter
        visible: root.form === "face"
        implicitWidth: KodosiTheme.scaled(26)
        implicitHeight: KodosiTheme.scaled(26)
        hoverEnabled: true
        activeFocusOnTab: true
        scale: pressed ? 0.9 : 1
        Accessible.name: answer.text
        Accessible.description: ToolTip.text
        ToolTip.visible: hovered
        ToolTip.text: root.question ? root.question.question : ""
        ToolTip.delay: Tip.delay
        onClicked: Models.DesktopState.openDosi()

        Behavior on scale { NumberAnimation { duration: KodosiTheme.motionHover; easing.type: Easing.OutCubic } }

        contentItem: Item {
            DosiFace {
                anchors.centerIn: parent
                size: 16
                mood: "asking"
            }
        }
        background: Item {
            Bezel {
                anchors.fill: parent
                radius: KodosiTheme.radiusXs
                quiet: true
                pressed: faceKey.pressed
                fill: KodosiTheme.look.buttonFace(true)
                opacity: faceKey.hovered ? 1 : 0
                visible: opacity > 0

                Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionHover } }
            }
            KFocusIndicator { active: faceKey.visualFocus }
        }
    }
}
