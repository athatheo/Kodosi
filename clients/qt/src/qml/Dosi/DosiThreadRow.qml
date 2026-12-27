pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// A row of the conversation with Dosi.
ChatEntry {
    id: root

    readonly property var row: modelData
    readonly property string kind: row.kind || ""

    signal held()
    signal linkActivated(string link)

    reportKind: kind === "text" && !row.live ? "dosiReply" : ""
    words: (kind === "person" || kind === "text") && !row.live ? row.text || "" : ""
    gap: kind === "divider" ? 14 : kind === "person" || row.starts ? 12 : 6
    view: kind === "divider" ? dividerView : kind === "person" ? personView : turnView

    Component {
        id: dividerView
        Item {
            height: KodosiTheme.scaled(16)

            Rectangle {
                anchors.left: parent.left
                anchors.right: label.left
                anchors.rightMargin: 8
                anchors.verticalCenter: parent.verticalCenter
                height: 1
                color: KodosiTheme.alpha(KodosiTheme.hairline, 0.45)
            }
            PlainLabel {
                id: label
                anchors.centerIn: parent
                text: root.row.label || ""
                color: KodosiTheme.inkFaint
                font.family: "monospace"
                font.pixelSize: KodosiTheme.fontCaption2
                font.letterSpacing: 0.4
            }
            Rectangle {
                anchors.left: label.right
                anchors.leftMargin: 8
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                height: 1
                color: KodosiTheme.alpha(KodosiTheme.hairline, 0.45)
            }
        }
    }
    Component {
        id: personView
        Item {
            height: bubble.height + (waiting.visible ? waiting.height + 4 : 0)

            PersonBubble {
                id: bubble

                width: parent.width
                line: root.row
                noteOpen: Models.Dosi.thread.opened.includes(root.row.id + ".note")
                onLinkActivated: link => root.linkActivated(link)
                onNoteToggled: {
                    root.held()
                    Models.Dosi.thread.toggle(root.row.id + ".note")
                }
            }
            Row {
                id: waiting
                anchors.right: parent.right
                anchors.top: bubble.bottom
                anchors.topMargin: 4
                spacing: 4
                visible: (root.row.waiting || "").length > 0

                KIcon {
                    anchors.verticalCenter: parent.verticalCenter
                    size: KodosiTheme.scaled(10)
                    name: "clock"
                    color: KodosiTheme.inkFaint
                }
                Footnote {
                    anchors.verticalCenter: parent.verticalCenter
                    text: root.row.cancellation || qsTr("Waiting for %1").arg(root.row.waiting || "")
                    color: KodosiTheme.inkFaint
                }
                KIconButton {
                    anchors.verticalCenter: parent.verticalCenter
                    glyph: "close"
                    size: 20
                    visible: !root.row.cancellation
                    Accessible.name: qsTr("Do not send")
                    onClicked: Models.Dosi.unqueue(root.row.id)
                }
            }
        }
    }
    Component {
        id: turnView
        Item {
            height: content.height

            DosiFace {
                visible: root.row.starts === true
                size: 20
                mood: root.row.turn === Models.Dosi.status.turn ? Models.Dosi.status.mood : "resting"
                still: true
            }
            Loader {
                id: content
                x: 28
                width: parent.width - 28
                sourceComponent: root.kind === "text" ? proseView
                    : root.kind === "reasoning" || root.kind === "canvasFile" ? traceView
                    : root.kind === "work" ? stepsView
                    : root.kind === "question" ? questionView
                    : root.row.tone === "stopped" || root.row.tone === "fresh" ? endView : noticeView
            }
        }
    }
    Component {
        id: proseView
        AgentProse {
            rows: Models.Dosi.prose(root.row.id)
            live: root.row.live === true
            onLinkActivated: link => root.linkActivated(link)
        }
    }
    Component {
        id: traceView
        ChatTrace {
            shown: root.visible
            line: root.row
            open: Models.Dosi.thread.opened.includes(root.row.id)
            available: !!root.row.canvasId && !!root.row.key
            onHeld: root.held()
            look: KodosiTheme.look
            onToggleRequested: {
                root.held()
                Models.Dosi.thread.toggle(root.row.id)
            }
            onFileRequested: key => Models.Dosi.show(root.row.id, root.row.canvasId, key)
        }
    }
    Component {
        id: stepsView
        DosiSteps {
            row: root.row
            onLinkActivated: link => root.linkActivated(link)
            onHeld: root.held()
        }
    }
    Component {
        id: questionView
        DosiQuestion {
            row: root.row
        }
    }
    Component {
        id: endView

        Row {
            WordPill { text: root.row.tone === "fresh" ? qsTr("Fresh start") : qsTr("Stopped") }
        }
    }
    Component {
        id: noticeView

        Item {
            id: notice

            readonly property bool unsent: root.row.tone === "unsent"

            height: said.implicitHeight + 22

            Raised {
                anchors.fill: parent
                radius: KodosiTheme.radiusLg
                fill: KodosiTheme.raised
            }
            Column {
                id: said

                x: 12
                y: 11
                width: parent.width - 24
                spacing: 7

                Row {
                    spacing: 8

                    KIcon {
                        anchors.verticalCenter: parent.verticalCenter
                        size: KodosiTheme.scaled(13)
                        name: root.row.tone === "signIn" ? "key" : "warning"
                        solid: true
                        color: KodosiTheme.caution
                    }
                    Footnote {
                        anchors.verticalCenter: parent.verticalCenter
                        // An unsent message has no other title than its reason.
                        width: Math.min(implicitWidth, said.width - x)
                        text: notice.unsent ? root.row.text || "" : root.row.tone === "signIn" ? qsTr("Dosi needs you to sign in")
                            : qsTr("Dosi stopped")
                        wraps: true
                        color: KodosiTheme.ink
                        font.weight: Font.DemiBold
                    }
                }
                KReadOnlyText {
                    width: parent.width
                    visible: !notice.unsent && (root.row.text || "").length > 0
                    text: root.row.text || ""
                    color: KodosiTheme.inkMuted
                    font.pixelSize: KodosiTheme.fontFootnote
                }
                KButton {
                    visible: root.row.tone === "signIn" && !root.row.computer && root.index === Models.Dosi.thread.count - 1
                    compact: true
                    text: qsTr("Open Settings")
                    onClicked: Models.Workbench.showSettings(Models.Workbench.Dosi)
                }
            }
        }
    }
}
