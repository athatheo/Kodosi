import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

Question {
    id: root

    property bool restart: false
    property int terminals: 0
    property bool dosiWorking: false

    function request(restarting: bool): void {
        restart = restarting;
        terminals = restarting ? Models.ApplicationLifecycle.restartStops : Models.Sessions.localCount();
        dosiWorking = Models.Dosi.worksHere;
        if ((terminals === 0 && !dosiWorking) || Models.ApplicationLifecycle.hostForeground)
            finish();
        else
            open();
    }
    function finish(): void {
        if (restart)
            Models.ApplicationLifecycle.restart();
        else
            Models.ApplicationLifecycle.quit();
    }

    destructive: true
    title: restart ? qsTr("Restart Kodosi?") : qsTr("Quit Kodosi?")
    message: {
        const sessions = root.terminals === 0 ? "" : root.restart
            ? qsTr("%n running programs stop.", "", root.terminals)
            : qsTr("%n sessions on this computer stop. They start again when Kodosi opens.", "", root.terminals);
        const dosi = root.dosiWorking ? qsTr("Dosi's work on this computer stops.") : "";
        return sessions.length > 0 && dosi.length > 0 ? sessions + " " + dosi : sessions + dosi;
    }

    onAccepted: finish()
    action: restart ? qsTr("Restart") : qsTr("Quit")
}
