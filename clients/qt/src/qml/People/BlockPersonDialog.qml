pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

Question {
    property string username: ""
    property string fullName: ""

    function ask(handle: string, name: string): void {
        username = handle;
        fullName = name;
        open();
    }

    destructive: true
    title: qsTr("Block %1?").arg(fullName)
    message: qsTr("They cannot send you friend requests. If you are friends, you stop sharing sessions and leave each other’s projects.")
    action: qsTr("Block")

    onAccepted: Models.People.block(username)
}
