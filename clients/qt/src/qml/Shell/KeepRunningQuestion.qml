import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

KDialog {
    id: root

    signal kept

    standardButtons: Dialog.Ok | Dialog.Discard
    title: qsTr("Keep Kodosi running when you close the window?")

    action: qsTr("Keep running")
    onAboutToShow: standardButton(Dialog.Discard).text = qsTr("Quit Kodosi")
    onAccepted: {
        Models.DesktopSettings.keepRunning = true;
        root.kept();
    }
    onDiscarded: {
        Models.DesktopSettings.keepRunning = false;
        close();
        Models.ApplicationLifecycle.quit();
    }

    Column {
        spacing: 10
        width: 340

        PlainLabel {
            color: KodosiTheme.inkMuted
            text: qsTr("Your sessions keep running. Kodosi stays in the system tray.")
            width: parent.width
            wraps: true
        }
        PlainLabel {
            color: KodosiTheme.inkMuted
            text: Models.Dosi.worksHere
                ? qsTr("Your sessions stop when Kodosi quits. They restart when you reopen it.") + " " + qsTr("Dosi's work on this computer stops.")
                : qsTr("Your sessions stop when Kodosi quits. They restart when you reopen it.")
            width: parent.width
            wraps: true
        }
        Caption {
            text: qsTr("You can change it later in Settings.")
            width: parent.width
            wraps: true
        }
    }
}
