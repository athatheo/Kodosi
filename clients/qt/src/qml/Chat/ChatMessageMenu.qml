pragma ComponentBehavior: Bound
pragma Translator: "ChatThread"

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

KMenu {
    id: root

    required property bool draftable
    required property string draft
    property string message: ""
    signal writeDraft(string words)
    signal findRequested

    function showFor(item: Item, words: string, x: real, y: real): void {
        message = words
        popup(item, x, y)
    }
    function discard(): void {
        message = ""
        close()
    }
    KMenuItem {
        text: qsTr("Copy")
        iconName: "copy"
        onTriggered: if (root.message.length) Models.DesktopFiles.copyText(root.message)
    }
    KMenuItem {
        text: qsTr("Quote in reply")
        enabled: root.draftable
        onTriggered: {
            if (enabled && root.message.length)
                root.writeDraft((root.draft.length ? root.draft + "\n\n" : "")
                    + root.message.split("\n").map(line => "> " + line).join("\n") + "\n\n")
        }
    }
    KMenuItem {
        text: qsTr("Use as new draft")
        enabled: root.draftable && !root.draft.length
        onTriggered: if (enabled && root.message.length) root.writeDraft(root.message)
    }
    KMenuItem {
        text: qsTr("Find in chat")
        iconName: "search"
        onTriggered: root.findRequested()
    }
}
