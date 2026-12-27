pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// The steps that let this computer into a signed-in account: a code for another device, the recovery
/// key, or a fresh start. The sign-in sheet shows it as its last step, and Settings while it is open.
ColumnLayout {
    id: root

    readonly property string step: Models.Account.step
    readonly property bool waiting: step === "showingCode"
    readonly property bool resetWaits: step === "waiting"
    /// The engine works on the way that the person picked.
    readonly property bool working: step === "asking" || step === "recovering" || step === "startingFresh"
    /// In a narrow place, such as the sign-in sheet, the choices stand one below the other.
    readonly property bool narrow: width < 520
    readonly property string person: Models.Account.userId
    property bool recovering: false

    spacing: 16

    onVisibleChanged: if (!visible) recovering = false
    onWaitingChanged: if (waiting) recovering = false
    onResetWaitsChanged: if (resetWaits) recovering = false
    // The key of one account is not for the next.
    onPersonChanged: recovering = false

    EmptyState {
        Layout.fillWidth: true
        title: root.waiting ? qsTr("Scan or type this code on one of your devices") : qsTr("Approve this computer")
        message: root.waiting ? qsTr("On that device, open Settings and choose Add a device.")
            : root.resetWaits ? qsTr("This computer can start fresh after %1. Until then, your other devices can stop it. To keep your friends and projects, approve this computer from one of them.").arg(Models.Devices.readyAt(Models.Account.state.reset))
            : qsTr("One of your devices must approve this computer once.")
    }
    ScanCode {
        Layout.alignment: Qt.AlignHCenter
        Layout.preferredWidth: 200
        Layout.preferredHeight: 200
        visible: root.waiting
        rows: Models.Account.state.qr || []
        Accessible.name: qsTr("QR code of this code")
    }
    CodeKeys {
        Layout.alignment: Qt.AlignHCenter
        visible: root.waiting
        room: root.width
        code: (Models.Account.state.code || "")
        Accessible.name: qsTr("Device approval code") + " " + (Models.Account.state.code || "")
    }
    GridLayout {
        Layout.alignment: Qt.AlignHCenter
        Layout.fillWidth: root.narrow
        columns: root.narrow ? 1 : 4
        columnSpacing: 8
        rowSpacing: 8
        enabled: !root.working

        KButton {
            Layout.fillWidth: root.narrow
            variant: root.waiting ? KButton.Ghost : KButton.Primary
            text: root.waiting ? qsTr("Cancel") : qsTr("Get a code")
            visible: !root.resetWaits

            onClicked: root.waiting ? Models.Account.cancelApproval() : Models.Account.requestApproval()
        }
        KButton {
            Layout.fillWidth: root.narrow
            text: qsTr("Use my recovery key")
            visible: !root.waiting && !root.recovering && !root.resetWaits

            onClicked: root.recovering = true
        }
        KButton {
            Layout.fillWidth: root.narrow
            text: root.resetWaits ? qsTr("Start fresh") : qsTr("Start fresh…")
            variant: root.resetWaits ? KButton.Primary : KButton.Ghost
            visible: !root.waiting
            enabled: !root.resetWaits || Models.Account.state.reset.ready === true

            onClicked: root.resetWaits ? Models.Account.startFresh() : startFresh.open()
        }
        KButton {
            Layout.fillWidth: root.narrow
            text: qsTr("Do not start fresh")
            variant: KButton.Ghost
            visible: root.resetWaits

            onClicked: Models.Account.stopReset()
        }
    }
    Loader {
        Layout.alignment: Qt.AlignHCenter
        Layout.fillWidth: true
        Layout.maximumWidth: 468
        active: root.recovering
        visible: active

        sourceComponent: RowLayout {
            spacing: 8

            KTextField {
                id: recoveryKeyField

                Accessible.name: qsTr("Recovery key")
                Layout.fillWidth: true
                Layout.preferredHeight: 30
                inputMethodHints: Qt.ImhSensitiveData | Qt.ImhNoPredictiveText
                font.family: "monospace"
                placeholderText: qsTr("Recovery key")
                onAccepted: if (recover.enabled) recover.clicked()
            }
            KButton {
                id: recover

                compact: true
                variant: KButton.Primary
                enabled: recoveryKeyField.text.trim().length > 0
                text: qsTr("Approve")

                onClicked: Models.Account.useRecoveryKey(recoveryKeyField.text.trim())
            }
        }
    }
    Footnote {
        visible: Models.Account.message.length > 0
        text: Models.Account.message
        color: KodosiTheme.danger
        horizontalAlignment: Text.AlignHCenter
        wraps: true
    }
    Question {
        id: startFresh

        destructive: true
        title: qsTr("Start fresh on this computer?")
        message: qsTr("Your other devices lose access until you approve them again from this computer. Friends must confirm your identity again. You must recreate your projects. If your account has devices, this computer waits a day. To keep your friends and projects, cancel and use another device or a recovery key.")

        onAccepted: Models.Account.startFresh()
        action: qsTr("Start fresh")
    }
}
