import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

KDialog {
    id: root

    signal kept

    objectName: "window.keepRunning"
    standardButtons: Dialog.Ok | Dialog.Discard
    title: qsTr("Keep Kodosi running when you close the window?")

    onAboutToShow: {
        standardButton(Dialog.Ok).text = qsTr("Keep running");
        standardButton(Dialog.Discard).text = qsTr("Quit Kodosi");
    }
    onAccepted: {
        Models.DesktopSettings.keepRunning = true;
        root.kept();
    }
    onDiscarded: {
        Models.DesktopSettings.keepRunning = false;
        close();
        Qt.quit();
    }

    Column {
        spacing: 10
        width: 340

        PlainLabel {
            color: KodosiTheme.inkMuted
            text: qsTr("Your sessions keep running, and Kodosi stays in the system tray.")
            width: parent.width
            wrapMode: Text.WordWrap
        }
        PlainLabel {
            color: KodosiTheme.inkMuted
            text: Models.Dosi.workingHere
                ? qsTr("If Kodosi quits, your sessions stop, and start again when it opens.") + " " + qsTr("Dosi's work on this computer stops.")
                : qsTr("If Kodosi quits, your sessions stop, and start again when it opens.")
            width: parent.width
            wrapMode: Text.WordWrap
        }
        PlainLabel {
            color: KodosiTheme.inkFaint
            font.pixelSize: KodosiTheme.fontCaption
            text: qsTr("You can change it later in Settings.")
            width: parent.width
            wrapMode: Text.WordWrap
        }
    }
}
