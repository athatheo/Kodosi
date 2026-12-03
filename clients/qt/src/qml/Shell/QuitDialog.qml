import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

KDialog {
    id: root

    property bool restart: false
    property int terminals: 0

    function request(restarting: bool): void {
        restart = restarting;
        terminals = restarting ? Models.ApplicationLifecycle.restartStops : Models.Sessions.sessions.filter(session => session.kind === "local").length;
        if (terminals === 0 || Models.ApplicationLifecycle.hostForeground)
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
        text: root.restart ? qsTr("%n running programs stop.", "", root.terminals) : qsTr("%n sessions on this computer stop. They start again when Kodosi opens.", "", root.terminals)
        width: 340
        wrapMode: Text.WordWrap
    }
}
