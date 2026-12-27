import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// Asks before a session closes.
Question {
    property string sessionId: ""
    property string sessionName: ""

    function ask(id: string): void {
        sessionId = id;
        sessionName = Models.Sessions.of(id).fields.name || "";
        open();
    }

    destructive: true
    title: qsTr("Close %1?").arg(sessionName)
    message: qsTr("Its programs stop.") + (Models.Canvas.codeDrafts.includes(sessionId)
        ? " " + qsTr("After closing, reopen Code in the same folder within 30 days to recover your draft.") : "")
    action: qsTr("Close")
    onAccepted: {
        Models.Canvas.flushCodeDrafts();
        Models.SessionActions.close(sessionId);
    }
}
