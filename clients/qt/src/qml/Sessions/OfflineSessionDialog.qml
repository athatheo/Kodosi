import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

/// Asks about sessions whose computer is away: they wait hidden until it is back, or close for good.
KDialog {
    id: root

    property var sessionIds: []
    property string host: ""

    function ask(ids: var): void {
        sessionIds = ids;
        host = Models.Sessions.of(ids[0] ?? "").fields.hostLabel || "";
        open();
    }

    Loader {
        active: root.sessionIds.some(id => Models.Canvas.codeDrafts.includes(id))
        sourceComponent: PlainLabel {
            width: 340
            wraps: true
            text: qsTranslate("CloseSessionDialog", "After closing, reopen Code in the same folder within 30 days to recover your draft.")
            color: KodosiTheme.inkMuted
        }
    }

    standardButtons: Dialog.Ok | Dialog.Discard | Dialog.Cancel
    title: qsTr("%1 is offline").arg(host)
    action: qsTr("Hide until it's back")
    onAboutToShow: standardButton(Dialog.Discard).text = qsTr("Close forever")
    onAccepted: sessionIds.forEach(id => Models.SessionActions.hide(id))
    onDiscarded: {
        Models.Canvas.flushCodeDrafts();
        sessionIds.forEach(id => Models.SessionActions.close(id));
        close();
    }
}
