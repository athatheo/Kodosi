import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

Question {
    title: qsTr("Sign out?")
    message: qsTr("Sharing ends. Sessions on this computer keep running.")

    onAccepted: {
        Models.Canvas.flushCodeDrafts();
        Models.Account.logout();
    }
    action: qsTr("Sign out")
}
