import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

Question {
    title: qsTr("Sign out?")
    message: qsTr("Sharing ends. Sessions on this computer keep running.") + (Models.Canvas.codeDrafts.length > 0
        ? " " + qsTranslate("QuitDialog", "Unsaved changes in Code will be lost.") : "")

    onAccepted: Models.Account.logout()
    action: qsTr("Sign out")
}
