import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

KDialog {
    id: root

    property bool restart: false
    property int terminals: 0
    property bool dosiWorking: false

    function request(restarting: bool): void {
        restart = restarting;
        terminals = restarting ? Models.ApplicationLifecycle.restartStops : Models.Sessions.sessions.filter(session => session.kind === "local").length;
        dosiWorking = !restarting && Models.Dosi.workingHere;
        if ((terminals === 0 && !dosiWorking) || Models.ApplicationLifecycle.hostForeground)
            finish();
        else
            open();
    }
    function finish(): void {
        if (restart)
            Models.ApplicationLifecycle.restart();
        else
            Qt.quit();
    }

    destructive: true
    standardButtons: Dialog.Ok | Dialog.Cancel
    title: restart ? qsTr("Restart Kodosi?") : qsTr("Quit Kodosi?")

    onAccepted: finish()
    onAboutToShow: standardButton(Dialog.Ok).text = restart ? qsTr("Restart") : qsTr("Quit")

    PlainLabel {
        color: KodosiTheme.inkMuted
        text: {
            if (root.restart)
                return qsTr("%n running programs stop.", "", root.terminals);
            const sessions = root.terminals > 0
                ? qsTr("%n sessions on this computer stop. They start again when Kodosi opens.", "", root.terminals)
                : "";
            const dosi = root.dosiWorking ? qsTr("Dosi's work on this computer stops.") : "";
            return sessions.length > 0 && dosi.length > 0 ? sessions + " " + dosi : sessions + dosi;
        }
        width: 340
        wrapMode: Text.WordWrap
    }
}
