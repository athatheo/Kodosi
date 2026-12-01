import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

KDialog {
    id: root

    property url link
    property string target: ""
    property string reason: ""
    property string trust: qsTr("The link comes from terminal output. Open it only if you trust it.")
    readonly property bool refused: reason.length > 0

    signal copyRequested(string target)

    function ask(asked: url, shown: string): void {
        if (visible)
            return;
        link = asked;
        target = shown;
        reason = "";
        open();
    }

    function refuse(shown: string, why: string): void {
        if (visible)
            return;
        target = shown;
        reason = why;
        open();
    }

    // Opens a link of words that belong to no session when the rule of every link opens it at once,
    // and otherwise asks about it or says why Kodosi does not open it. A file in words that came
    // from `computer`, another computer, is on that computer.
    function follow(link: string, computer: string): void {
        const decision = Models.Markdown.follow(link, computer);
        if (decision.action === "ask")
            ask(decision.url, decision.shown);
        else if (decision.action === "refuse")
            refuse(decision.shown, decision.reason);
    }

    standardButtons: refused ? Dialog.Ok | Dialog.Apply : Dialog.Ok | Dialog.Cancel
    title: refused ? qsTr("Kodosi does not open this link") : qsTr("Open this link in another app?")
    onOpened: {
        if (refused)
            standardButton(Dialog.Apply).text = qsTr("Copy Link");
        else
            standardButton(Dialog.Ok).text = qsTr("Open");
    }
    onAccepted: {
        if (!refused)
            Qt.openUrlExternally(link);
    }
    onApplied: {
        copyRequested(target);
        close();
    }

    Column {
        width: 380
        spacing: 10

        PlainLabel {
            width: parent.width
            visible: root.refused
            text: root.reason
            color: KodosiTheme.inkMuted
            wrapMode: Text.WordWrap
        }
        PlainLabel {
            width: parent.width
            text: root.target
            wrapMode: Text.WrapAnywhere
        }
        PlainLabel {
            width: parent.width
            visible: !root.refused
            text: root.trust
            color: KodosiTheme.inkMuted
            wrapMode: Text.WordWrap
        }
    }
}
