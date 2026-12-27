pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// A row of the chat with an agent.
ChatEntry {
    id: root

    required property Models.SessionChat chat
    required property var session
    required property string agent
    required property string program
    required property var canvasFiles
    required property bool shown
    required property string foundPart
    required property bool locating
    readonly property var line: modelData
    readonly property string kind: line.kind || ""
    readonly property bool mine: kind === "person" && !line.relay
        && (!line.byId || !Models.Account.signedIn || line.byId === Models.Account.userId)
    readonly property string noteKey: line.id + ".note"
    readonly property bool agents: line.agents === true
    readonly property bool lead: agents && line.lead === true

    signal held()
    signal partFound(Item part)
    signal linkActivated(string link)
    signal fileRequested(string key)
    signal pictureOpened(string name)

    z: pointed ? 2 : 1
    reportKind: kind === "pictures" ? "image" : !line.live && (kind === "answer" || kind === "plan") ? "agentReply" : ""
    words: (kind === "answer" || kind === "plan" || kind === "person") && !line.live ? line.text || "" : ""
    gap: kind === "day" ? 14 : kind === "person" ? (mine ? 18 : 16) : agents ? (lead ? 16 : 0) : 10
    view: kind === "day" ? dayView
        : kind === "person" ? personView
        : agents ? agentView : line.note === "reverted" ? revertedView : compactedView

    component TurnFoot: Row {
        id: foot

        readonly property bool copies: !!root.line.text
        readonly property bool cut: (root.line.end || "done") !== "done"

        leftPadding: copies && !cut ? -6 : 0
        spacing: 8

        WordPill {
            anchors.verticalCenter: parent.verticalCenter
            visible: foot.cut
            look: root.look
            text: root.line.end === "stopped" ? qsTr("Stopped") : root.line.end === "failed" ? qsTr("Failed")
                : root.line.end === "refused" ? qsTr("Refused") : ""
        }
        CopyKey {
            anchors.verticalCenter: parent.verticalCenter
            visible: foot.copies
            shown: root.line.latest === true || root.pointed || root.activeFocus
            message: root.line.text || ""
            terminalLook: root.look
        }
        Caption {
            anchors.verticalCenter: parent.verticalCenter
            visible: text.length > 0
            text: root.line.worked || ""
            color: root.look.inkFaint
        }
    }

    Component {
        id: dayView

        DayDivider {
            date: new Date(root.line.at)
            look: root.look
            height: implicitHeight + 4
        }
    }
    Component {
        id: personView

        PersonBubble {
            id: bubble

            line: root.line
            mine: root.mine
            noteOpen: root.chat.thread.opened.includes(root.noteKey)
            chat: root.chat
            look: root.look
            onLinkActivated: link => root.linkActivated(link)
            onNoteToggled: {
                root.held()
                root.chat.thread.toggle(root.noteKey)
            }
            onPictureOpened: name => root.pictureOpened(name)

            CopyKey {
                x: bubble.bubbleStart - width - 6
                y: bubble.height - height - 5
                size: 22
                enabled: root.words.length > 0
                message: root.words
                shown: root.pointed
                terminalLook: root.look
            }
        }
    }
    Component {
        id: revertedView

        Caption {
            text: qsTr("Chat rewound. File changes remain.")
            wraps: true
            horizontalAlignment: Text.AlignHCenter
            color: root.look.inkMuted
        }
    }
    Component {
        id: compactedView

        Item {
            implicitHeight: compacted.implicitHeight

            WordPill {
                id: compacted

                anchors.centerIn: parent
                look: root.look
                text: qsTr("compacted")
            }
        }
    }
    Component {
        id: agentView

        Column {
            id: part

            Row {
                visible: root.lead
                topPadding: 2
                bottomPadding: 2
                spacing: 6
                Accessible.role: Accessible.Heading
                Accessible.name: root.agent

                AgentMark {
                    anchors.verticalCenter: parent.verticalCenter
                    size: 17
                    program: root.program
                    account: root.session.programAccount ?? -1
                }
                PlainLabel {
                    anchors.verticalCenter: parent.verticalCenter
                    text: root.agent
                    color: root.look.ink
                    font.weight: Font.DemiBold
                }
                PlainLabel {
                    anchors.verticalCenter: parent.verticalCenter
                    text: (root.kind === "now" ? new Date() : new Date(root.line.at))
                        .toLocaleTimeString(Qt.locale(), Locale.ShortFormat)
                    visible: root.kind === "now" || root.line.at > 0
                    color: root.look.inkFaint
                    font.pixelSize: KodosiTheme.fontCaption2
                }
            }
            Loader {
                width: part.width
                sourceComponent: root.kind === "answer" ? answerView
                    : root.kind === "plan" ? planView
                    : root.kind === "work" ? workView
                    : root.kind === "reasoning" || root.kind === "canvasFile" || root.kind === "sources" ? traceView
                    : root.kind === "pictures" ? picturesView
                    : root.kind === "end" ? endView
                    : root.kind === "now" ? nowView : noteView
            }
        }
    }
    Component {
        id: answerView

        Column {
            topPadding: 6
            spacing: 2

            AgentProse {
                width: parent.width
                rows: root.chat.prose(root.line.id)
                live: root.line.live === true
                look: root.look
                onLinkActivated: link => root.linkActivated(link)
            }
            TurnFoot { visible: root.line.ends === true }
        }
    }
    Component {
        id: planView

        Column {
            topPadding: 8
            spacing: 6

            Row {
                spacing: 5

                KIcon {
                    anchors.verticalCenter: parent.verticalCenter
                    size: KodosiTheme.scaled(11)
                    name: "tasks"
                    color: root.look.inkMuted
                }
                Caption {
                    text: qsTr("Plan")
                    color: root.look.inkMuted
                    font.weight: Font.Medium
                }
            }
            ChatPlan {
                width: parent.width
                rows: root.chat.prose(root.line.id)
                live: root.line.live === true
                look: root.look
                onLinkActivated: link => root.linkActivated(link)
            }
            TurnFoot { visible: root.line.ends === true }
        }
    }
    Component {
        id: workView

        ChatWork {
            topPadding: 4
            line: root.line
            chat: root.chat
            look: root.look
            findTarget: root.found ? root.foundPart : ""
            locating: root.locating && findTarget.length > 0
            onStepLocated: step => root.partFound(step)
            onHeld: root.held()
            onLinkActivated: link => root.linkActivated(link)
            onPictureOpened: name => root.pictureOpened(name)
        }
    }
    Component {
        id: traceView

        ChatTrace {
            shown: root.shown
            open: root.chat.thread.opened.includes(root.line.id)
            line: root.line
            look: root.look
            available: root.kind === "canvasFile" && root.canvasFiles.includes(root.line.key)
            onHeld: root.held()
            onToggleRequested: {
                root.held()
                root.chat.thread.toggle(root.line.id)
            }
            onFileRequested: key => root.fileRequested(key)
            onLinkActivated: link => root.linkActivated(link)
        }
    }
    Component {
        id: picturesView

        Column {
            id: album

            topPadding: 6
            spacing: 6

            ChatPictures {
                chat: root.chat
                pictures: root.line.pictures || []
                kind: "shown"
                room: album.width
                look: root.look
                onOpened: name => root.pictureOpened(name)
            }
            KReadOnlyText {
                width: album.width
                visible: text.length > 0
                text: root.line.text || ""
                color: root.look.inkMuted
                font.pixelSize: KodosiTheme.fontFootnote
                look: root.look
                Accessible.ignored: true
            }
        }
    }
    Component {
        id: endView

        TurnFoot { topPadding: copies ? 4 : 8 }
    }
    Component {
        id: noteView

        Row {
            id: notice

            readonly property bool recap: root.line.note === "recap"

            topPadding: 10
            spacing: 8

            KIcon {
                size: KodosiTheme.scaled(13)
                y: 12
                name: notice.recap ? "text-append" : root.line.note === "signedOut" ? "key" : "warning"
                solid: !notice.recap
                color: notice.recap ? root.look.inkFaint : root.line.note === "signedOut" ? root.look.accent : root.look.caution
            }
            Column {
                width: parent.width - 21
                spacing: notice.recap ? 3 : 4

                KReadOnlyText {
                    width: parent.width
                    text: notice.recap ? qsTr("Recap")
                        : root.line.note === "signedOut" ? qsTr("Needs you to sign in") : root.line.error || ""
                    color: notice.recap ? root.look.inkMuted : root.look.ink
                    font.pixelSize: KodosiTheme.fontFootnote
                    font.weight: Font.DemiBold
                    look: root.look
                }
                KReadOnlyText {
                    width: parent.width
                    visible: text.length > 0
                    text: root.line.note === "signedOut" ? qsTr("Sign in with its own steps in the terminal.") : root.line.text || ""
                    color: root.look.inkMuted
                    font.pixelSize: KodosiTheme.fontFootnote
                    look: root.look
                }
            }
        }
    }
    Component {
        id: nowView

        Item {
            implicitHeight: KodosiTheme.scaled(20) + (root.lead ? 2 : 8)

            WorkingLabel {
                animate: root.shown
                y: root.lead ? 2 : 8
                width: Math.min(implicitWidth, parent.width)
                height: KodosiTheme.scaled(20)
                text: root.line.words || ""
                color: root.look.accentStrong
            }
        }
    }
}
