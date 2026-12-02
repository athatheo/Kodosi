pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

Item {
    id: root

    property string text: ""
    // The words as Mentions.said reads them, with the targets that they can mention.
    property var parts: Mentions.said(root.text, [])
    property var handoff: null
    property var pictures: []
    property var files: []
    property Models.SessionChat chat: null
    property Look look: KodosiTheme.look
    readonly property real widest: Math.max(0, width - 56 - 24)
    // Where the bubble starts, for a key that stands in the free room before it.
    readonly property real bubbleStart: bubble.x

    signal linkActivated(string link)
    signal pictureOpened(string name)

    implicitHeight: bubble.height
    Accessible.role: Accessible.StaticText
    Accessible.name: (handed.item as ChatHandOff)?.words ?? Mentions.plain(root.parts)

    Rectangle {
        id: bubble

        anchors.right: parent.right
        width: content.width + 24
        height: content.height + 16
        radius: 16
        bottomRightRadius: 6
        color: root.look.accentSoft

        Column {
            id: content

            x: 12
            y: 8
            spacing: 8

            ChatPictures {
                anchors.right: parent.right
                chat: root.chat
                pictures: root.pictures
                room: root.widest
                look: root.look
                onOpened: name => root.pictureOpened(name)
            }
            MentionText {
                id: words

                visible: !handed.active && root.text.length > 0
                width: Math.min(implicitWidth, root.widest)
                text: Prose.styled(Mentions.html(root.parts, "", root.look), root.look)
                parts: root.parts
                look: root.look
                Accessible.ignored: true
                onLinkActivated: link => root.linkActivated(link)
            }
            Loader {
                id: handed

                visible: active
                active: !!root.handoff
                sourceComponent: ChatHandOff {
                    handoff: root.handoff
                    look: root.look
                    widest: root.widest
                }
            }
            ChatFiles {
                files: root.files
                widest: root.widest
                look: root.look
            }
        }
    }
}
