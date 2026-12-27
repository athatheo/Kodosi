import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// What the window says above its page: that an update waits, what went wrong last, and that a device asks for something.
Item {
    id: root

    readonly property bool updates: Models.ApplicationLifecycle.updateInstalled && !updateDismissed
    property bool updateDismissed: false
    readonly property string problem: Models.AppState.error
    readonly property string device: {
        if (!Models.Account.signedIn
            || (Models.Workbench.page === Models.Workbench.Settings
                && Models.Workbench.settingsSection === Models.Workbench.Account))
            return "";
        if (Models.Account.ready) {
            const reset = Models.Devices.waitingReset;
            if (reset.resetId !== undefined)
                return qsTr("%1 asked to start fresh. Stop the request unless you made it.").arg(reset.deviceLabel);
            const requests = Models.Devices.waitingRequests;
            if (requests.length === 1)
                return qsTr("%1 wants to use your account.").arg(requests[0].deviceLabel);
            return requests.length > 1 ? qsTr("%1 devices want to use your account.").arg(requests.length) : "";
        }
        if (Models.Devices.approvalNoticeDismissed)
            return "";
        return Models.Account.step === "showingCode"
            ? qsTr("This computer waits for approval from another of your devices.")
            : qsTr("This computer needs approval before it can share.");
    }

    onProblemChanged: if (reading.running) reading.restart()

    Timer {
        id: reading
        interval: 8000
        running: !root.updates && root.problem.length > 0
        onTriggered: Models.AppState.clearError()
    }
    NoticePill {
        id: own

        shown: root.updates || root.problem.length > 0
        text: !root.updates ? root.problem
            : Qt.platform.os === "windows" && Models.ApplicationLifecycle.hostForeground
            ? qsTr("Kodosi was updated. Stop the kodosi host command, then restart Kodosi.")
            : qsTr("Kodosi was updated. Restart it to use the new version.")
        actionText: root.updates ? qsTr("Restart") : ""
        onActionClicked: Ask.quit(true)
        onDismissed: {
            if (root.updates)
                root.updateDismissed = true;
            else
                Models.AppState.clearError();
        }
    }
    NoticePill {
        shown: root.device.length > 0 && !own.shown
        sign: Models.Sessions.signNamed("hand")
        text: root.device
        actionText: Models.Account.ready ? (Models.Devices.waitingReset.resetId !== undefined ? qsTr("Review…") : qsTr("Approve…"))
            : Models.Account.step === "showingCode" ? qsTr("Show code") : qsTr("Open Settings")
        onActionClicked: Models.Workbench.showSettings(Models.Workbench.Account, Models.Account.ready)
        onDismissed: {
            if (Models.Account.ready)
                Models.Devices.dismissRequests();
            else
                Models.Devices.dismissApprovalNotice();
        }
    }
}
