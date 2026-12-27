pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

ColumnLayout {
    id: root

    readonly property var reset: Models.Devices.pendingReset
    readonly property bool resetAsked: reset.resetId !== undefined
    property bool copied: false

    /// Someone came here to approve a device: the keyboard goes to the code field, once.
    function takeCodeFocus(): void {
        if (!Models.Workbench.focusesDeviceCode)
            return;
        Models.Workbench.focusesDeviceCode = false;
        code.forceActiveFocus();
    }

    spacing: 18

    Component.onCompleted: takeCodeFocus()
    Component.onDestruction: Models.Devices.dropApproval()
    onVisibleChanged: if (!visible) Models.Devices.dropApproval()

    Connections {
        function onFocusesDeviceCodeChanged() {
            root.takeCodeFocus();
        }

        target: Models.Workbench
    }
    ColumnLayout {
        Layout.fillWidth: true
        Layout.topMargin: 10
        spacing: 16
        visible: !Models.Account.ready

        Row {
            Layout.alignment: Qt.AlignHCenter
            spacing: 14

            IconTile { iconName: "pair"; tint: KodosiTheme.tileGraphite; size: 44 }
            Row {
                anchors.verticalCenter: parent.verticalCenter
                spacing: 5

                SignPhase {
                    id: pulse
                    period: 1250
                    running: approval.waiting && !KodosiTheme.reduceMotion && KodosiTheme.shown
                }
                Repeater {
                    model: 3
                    Rectangle {
                        required property int index
                        readonly property real at: pulse.value * pulse.period - index * 190

                        anchors.verticalCenter: parent.verticalCenter
                        width: 5
                        height: 5
                        radius: 2.5
                        color: KodosiTheme.accent
                        opacity: !pulse.running || at < 0 || at >= 550 ? 0.3
                            : at < 275 ? 0.3 + 0.7 * at / 275
                            : 1 - 0.7 * (at - 275) / 275
                    }
                }
            }
            IconTile { iconName: Models.Devices.computerIcons[""]; tint: KodosiTheme.accent; size: 44 }
        }
        DeviceApproval {
            id: approval
            Layout.fillWidth: true
        }
    }
    ListGroup {
        Layout.fillWidth: true
        visible: Models.Account.ready && root.resetAsked
        title: qsTr("%1 asked to start fresh").arg(root.reset.deviceLabel ?? "")
        footer: qsTr("The requesting device can start fresh after %1. If it does, all your devices lose access. Stop the request unless you made it.").arg(Models.Devices.readyAt(root.reset))

        ListRow {
            iconName: "warning"
            tint: KodosiTheme.danger
            title: root.reset.deviceLabel ?? ""

            KButton {
                compact: true
                variant: KButton.Primary
                text: qsTr("Stop request")

                onClicked: Models.Devices.stopReset()
            }
        }
    }
    ListGroup {
        Layout.fillWidth: true
        visible: Models.Devices.devices.length > 0
        title: qsTr("Your devices")

        Repeater {
            model: Models.Devices.devices

            delegate: ListRow {
                id: deviceRow

                required property var modelData
                readonly property bool self: modelData.deviceId === Models.Account.state.deviceId
                readonly property bool recoveryKey: modelData.recoveryKey === true

                iconName: recoveryKey ? "key" : Models.Devices.computerIcons[modelData.deviceId] || "pair"
                tint: self ? KodosiTheme.accent : KodosiTheme.tileTeal
                title: recoveryKey ? qsTr("Recovery key") : deviceRow.modelData.label
                subtitle: recoveryKey ? qsTr("Approves a new device when you have no other device") : ""

                Tag { visible: deviceRow.self; text: qsTr("This computer"); tone: Tag.Accent }
                KIconButton {
                    Accessible.name: qsTr("Remove…")
                    destructive: true
                    glyph: "minus-circle"
                    visible: Models.Account.ready && !deviceRow.self

                    onClicked: {
                        revoke.deviceId = deviceRow.modelData.deviceId;
                        revoke.label = deviceRow.title;
                        revoke.message = deviceRow.modelData.removal;
                        revoke.open();
                    }
                }
            }
        }
    }
    ListGroup {
        Layout.fillWidth: true
        visible: Models.Account.ready
        title: qsTr("Add a device")
        footer: qsTr("A new phone scans a code from this computer. For another device, type the code that it shows.")

        Repeater {
            model: Models.Devices.requests

            delegate: ListRow {
                required property var modelData

                title: modelData.deviceLabel
                subtitle: qsTr("Waiting for approval")

                StatusSign { session: Models.Sessions.signNamed("hand") }
            }
        }
        ListRow {
            iconName: "scan"
            tint: KodosiTheme.tileBlue
            title: qsTr("A new phone scans a code")

            KButton {
                compact: true
                text: qsTr("Show a code")

                onClicked: {
                    Models.Devices.offer();
                    offer.open();
                }
            }
        }
        ListRow {
            iconName: "qr"
            tint: KodosiTheme.tileTeal
            title: qsTr("Code")

            KTextField {
                id: code

                Accessible.name: qsTr("Device approval code")
                Layout.preferredWidth: 180
                Layout.preferredHeight: 30
                font.family: "monospace"
                placeholderText: qsTr("Code")
                enabled: !Models.Devices.checking
                onVisibleChanged: if (!visible) clear()
                onAccepted: if (approve.enabled) approve.clicked()
            }
            KButton {
                id: approve
                compact: true
                variant: KButton.Primary
                enabled: !Models.Devices.checking && code.text.trim().length > 0
                working: Models.Devices.checking
                text: qsTr("Approve")

                onClicked: {
                    if (Models.Devices.approve(code.text.trim()))
                        code.clear();
                }
            }
        }
    }
    ListGroup {
        Layout.fillWidth: true
        visible: Models.Account.ready
        title: qsTr("If you lose all your devices")
        footer: qsTr("A recovery key approves a new device when you have no other device.")

        ListRow {
            iconName: "key"
            tint: KodosiTheme.tileAmber
            title: qsTr("Recovery key")

            KButton {
                compact: true
                text: Models.Devices.hasRecoveryKey ? qsTr("Make a new key…") : qsTr("Make a recovery key")

                onClicked: Models.Devices.hasRecoveryKey ? replaceRecoveryKey.open() : Models.Devices.makeRecoveryKey()
            }
        }
    }
    Connections {
        target: Models.Devices

        function onChanged() {
            if (Models.Devices.newRecoveryKey.length > 0 && !newRecoveryKey.opened) {
                root.copied = false;
                newRecoveryKey.open();
            } else if (Models.Devices.newRecoveryKey.length === 0 && newRecoveryKey.visible) {
                newRecoveryKey.close();
            }
            if (Models.Devices.offerState.length === 0 && offer.opened)
                offer.close();
        }
    }
    KDialog {
        id: offer

        readonly property string phase: Models.Devices.offerState
        readonly property bool showing: phase === "requesting" || phase === "shown"

        function nameClose(): void {
            const close = standardButton(Dialog.Close);
            if (close)
                close.text = phase === "approved" ? qsTr("Done")
                    : phase === "ended" || phase === "failed" ? qsTr("Close") : qsTr("Cancel");
        }

        standardButtons: Dialog.Close
        title: phase === "approved" ? "" : qsTr("Add a phone")

        onClosed: Models.Devices.endOffer()
        onPhaseChanged: nameClose()
        onOpened: nameClose()

        ColumnLayout {
            spacing: 16

            PlainLabel {
                Layout.preferredWidth: 340
                visible: offer.showing
                color: KodosiTheme.inkMuted
                horizontalAlignment: Text.AlignHCenter
                text: qsTr("On the new phone, open Kodosi and sign in. Then choose Scan the code on your computer.")
                wraps: true
            }
            ScanCode {
                Layout.alignment: Qt.AlignHCenter
                Layout.preferredWidth: 240
                Layout.preferredHeight: 240
                visible: offer.showing
                rows: Models.Devices.offerQr
                Accessible.name: qsTr("QR code for the new phone")
            }
            Footnote {
                Layout.fillWidth: true
                Layout.preferredWidth: 340
                visible: offer.showing
                color: KodosiTheme.inkFaint
                horizontalAlignment: Text.AlignHCenter
                text: qsTr("Waiting for the phone")
            }
            IconTile {
                Layout.alignment: Qt.AlignHCenter
                Layout.topMargin: 12
                visible: offer.phase === "approved"
                iconName: "check"
                tint: KodosiTheme.ready
                size: 48
            }
            PlainLabel {
                Layout.preferredWidth: 340
                visible: offer.phase === "approved" || offer.phase === "ended"
                font.pixelSize: KodosiTheme.fontHeadline + 2
                font.weight: Font.DemiBold
                horizontalAlignment: Text.AlignHCenter
                text: offer.phase === "ended" ? qsTr("This code no longer works.")
                    : Models.Devices.offerDetail.length > 0 ? qsTr("%1 is approved.").arg(Models.Devices.offerDetail)
                    : qsTr("The device is approved.")
                wraps: true
            }
            PlainLabel {
                Layout.preferredWidth: 340
                visible: offer.phase === "approved"
                color: KodosiTheme.inkMuted
                horizontalAlignment: Text.AlignHCenter
                text: qsTr("It can use your sessions and projects now.")
                wraps: true
            }
            PlainLabel {
                Layout.preferredWidth: 340
                visible: offer.phase === "failed"
                color: KodosiTheme.danger
                horizontalAlignment: Text.AlignHCenter
                text: Models.Devices.offerDetail
                wraps: true
            }
            KButton {
                Layout.alignment: Qt.AlignHCenter
                visible: offer.phase === "ended" || offer.phase === "failed"
                variant: KButton.Primary
                text: qsTr("Show a new code")

                onClicked: Models.Devices.offer()
            }
        }
    }
    Question {
        visible: root.visible && Models.Devices.checkedLabel.length > 0
        title: qsTr("Approve %1?").arg(Models.Devices.checkedLabel)
        message: qsTr("It gets all your sessions, projects and friends. Approve it only if you have that device with you.")

        onAccepted: Models.Devices.confirmApproval()
        onRejected: Models.Devices.dropApproval()
        action: qsTr("Approve")
    }
    Question {
        id: replaceRecoveryKey

        title: qsTr("Make a new recovery key?")
        message: qsTr("The recovery key that you have now stops working.")

        onAccepted: Models.Devices.makeRecoveryKey()
        action: qsTr("Make a new key")
    }
    KDialog {
        id: newRecoveryKey

        closePolicy: Popup.NoAutoClose
        standardButtons: Dialog.Ok
        title: qsTr("Your recovery key")

        onClosed: Models.Devices.forgetNewRecoveryKey()
        action: qsTr("I saved it")

        ColumnLayout {
            spacing: 14
            width: 400

            PlainLabel {
                color: KodosiTheme.inkMuted
                text: qsTr("Keep it in a safe place, such as a password manager. It approves a new device when you have no other device. Kodosi does not show it again.")
                wraps: true
            }
            // Selection copy would bypass the sensitive clipboard formats.
            PlainLabel {
                Accessible.name: qsTr("Recovery key")
                Layout.fillWidth: true
                font.family: "monospace"
                font.pixelSize: KodosiTheme.scaled(16)
                font.weight: Font.DemiBold
                horizontalAlignment: Text.AlignHCenter
                text: Models.Devices.newRecoveryKey
                wrapMode: Text.WrapAnywhere
            }
            KButton {
                Layout.alignment: Qt.AlignHCenter
                iconName: root.copied ? "check" : "copy"
                text: root.copied ? qsTr("Copied") : qsTr("Copy")

                onClicked: {
                    Models.Devices.copyNewRecoveryKey();
                    root.copied = true;
                }
            }
        }
    }
    Question {
        id: revoke

        property string deviceId: ""
        property string label: ""

        destructive: true
        title: qsTr("Remove %1?").arg(label)
        action: qsTr("Remove")

        onAccepted: Models.Devices.revoke(deviceId)
    }
}
