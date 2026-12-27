pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

KMenu {
    id: root

    required property bool draftable
    required property string draft
    property string message: ""
    property string reportKind: ""
    signal writeDraft(string words)
    signal findRequested

    function showFor(item: Item, words: string, kind: string, x: real, y: real): void {
        reportKind = kind
        message = words
        popup(item, x, y)
    }
    function discard(): void {
        reportKind = ""
        message = ""
        close()
    }
    KMenuItem {
        visible: root.message.length > 0
        text: qsTr("Copy")
        iconName: "copy"
        onTriggered: if (root.message.length) Models.DesktopFiles.copyText(root.message)
    }
    KMenuItem {
        visible: root.message.length > 0
        text: qsTr("Quote in reply")
        enabled: root.draftable
        onTriggered: {
            if (enabled && root.message.length)
                root.writeDraft((root.draft.length ? root.draft + "\n\n" : "")
                    + root.message.split("\n").map(line => "> " + line).join("\n") + "\n\n")
        }
    }
    KMenuItem {
        visible: root.message.length > 0
        text: qsTr("Use as new draft")
        enabled: root.draftable && !root.draft.length
        onTriggered: if (enabled && root.message.length) root.writeDraft(root.message)
    }
    KMenuItem {
        visible: root.message.length > 0
        text: qsTr("Find in chat")
        iconName: "search"
        onTriggered: root.findRequested()
    }
    KMenuSeparator { visible: root.message.length > 0 && root.reportKind.length > 0 }
    KMenuItem {
        visible: root.reportKind.length > 0
        text: qsTr("Report…")
        iconName: "flag"
        onTriggered: Ask.reportContent({ kind: root.reportKind }, root.message)
    }
}
