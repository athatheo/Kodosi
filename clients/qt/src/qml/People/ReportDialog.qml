pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

KDialog {
    id: root

    property var subject: ({})
    property string fullName: ""
    property string excerpt: ""
    property string failure: ""
    property bool sending: false
    property string reportId: ""
    property string reporter: ""
    readonly property bool person: subject.kind === "person"
    readonly property bool post: subject.kind === "projectMessage"

    readonly property ReportReceived receipt: ReportReceived { parent: root.parent }

    function ask(target: var, name: string, words: string): void {
        if (!Models.Account.ready) {
            Qt.openUrlExternally("https://kodosi.com/support#report");
            return;
        }
        if (visible || root.sending)
            return;
        reporter = Models.Account.userId;
        subject = target;
        fullName = name;
        excerpt = words;
        failure = "";
        reportId = Models.People.newReportId();
        open();
    }

    closePolicy: root.sending ? Popup.NoAutoClose : Popup.CloseOnEscape | Popup.CloseOnPressOutside
    contentWidth: 360
    title: person ? qsTr("Report %1").arg(fullName)
        : post ? qsTr("Report message")
        : subject.kind === "sketch" ? qsTr("Report sketch")
        : subject.kind === "image" ? qsTr("Report image")
        : subject.kind === "dosiReply" ? qsTr("Report Dosi reply") : qsTr("Report reply")
    onClosed: {
        sending = false;
        note.clear();
        subject = ({});
        excerpt = "";
        fullName = "";
        reporter = "";
    }
    Connections {
        target: Models.Account
        function onChanged(): void {
            if (root.visible && (!Models.Account.ready || Models.Account.userId !== root.reporter))
                root.close();
        }
    }
    onOpened: note.forceActiveFocus()

    Connections {
        target: Models.People
        enabled: root.visible && root.sending

        function onReported(id: string): void {
            if (root.reportId !== id)
                return;
            root.close();
            root.receipt.open();
        }
        function onReportFailed(id: string, message: string): void {
            if (root.reportId !== id)
                return;
            root.sending = false;
            root.failure = message;
            failureNote.Accessible.announce(message);
        }
    }
    footer: Item {
        implicitWidth: reportButtons.implicitWidth
        implicitHeight: reportButtons.implicitHeight

        DialogButtonBox {
            id: reportButtons

            anchors.fill: parent
            padding: 16
            topPadding: 4
            spacing: 8
            alignment: Qt.AlignRight
            background: Item {}

            onAccepted: {
                if (!sendReport.enabled || root.reporter !== Models.Account.userId)
                    return;
                root.failure = "";
                root.sending = true;
                Models.People.report(root.reportId, root.subject, note.text);
            }
            onRejected: root.close()

            KButton {
                id: sendReport

                DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole
                enabled: !root.sending && Models.Account.ready && (root.person || root.post || note.text.trim().length > 0)
                working: root.sending
                text: qsTr("Send report")
                variant: KButton.Primary
            }
            KButton {
                DialogButtonBox.buttonRole: DialogButtonBox.RejectRole
                enabled: !root.sending
                text: qsTr("Cancel")
                variant: KButton.Ghost
            }
        }
    }

    ColumnLayout {
        width: parent.width
        spacing: 12

        PlainLabel {
            color: KodosiTheme.inkMuted
            text: Models.Account.displayName + " → " + (Models.Account.state.reportServer || "")
            wraps: true
        }
        PlainLabel {
            color: KodosiTheme.inkMuted
            text: root.person ? qsTr("The server receives your account ID, their username and what you write here.")
                : root.post ? qsTr("The server receives your account ID, the project and message IDs and what you write here.")
                : qsTr("The server receives your account ID, the type of content and what you write here.")
            wraps: true
        }
        KButton {
            visible: root.excerpt.length > 0 && !note.length
            enabled: !root.sending
            text: qsTr("Add excerpt")
            onClicked: {
                note.text = Models.People.clippedNote(root.excerpt);
                note.forceActiveFocus();
            }
        }
        Well {
            Layout.fillWidth: true
            implicitHeight: Math.max(88, noteView.implicitHeight + 4)
            radius: KodosiTheme.radiusMd

            EditorScrollView {
                id: noteView
                anchors.fill: parent
                editor: note

                KTextArea {
                    id: note
                    enabled: !root.sending
                    placeholderText: root.person || root.post ? qsTr("What happened (optional)") : qsTr("What happened?")
                    KeyNavigation.priority: KeyNavigation.BeforeItem
                    KeyNavigation.tab: sendReport
                    onTextChanged: {
                        if (root.failure.length) {
                            root.reportId = Models.People.newReportId();
                            root.failure = "";
                        }
                        const kept = Models.People.clippedNote(note.text);
                        if (kept.length < note.length)
                            note.remove(kept.length, note.length);
                    }
                }
            }
        }
        PlainLabel {
            id: failureNote
            visible: root.failure.length > 0
            color: KodosiTheme.danger
            text: root.failure
            wraps: true
        }
    }
}
