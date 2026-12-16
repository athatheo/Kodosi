pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic

FocusScope {
    id: root

    property var rows: []
    property real listWidth: 300
    property alias filter: field.text
    property string highlighted: ""
    property bool hovering: false
    property bool subfolders: false
    property string initialHighlight: ""
    readonly property int visibleRows: 7
    readonly property real rowHeight: rows.some(row => !!row.subtitle) ? 44 : 32
    readonly property bool filters: rows.length > visibleRows || filter.length > 0
    readonly property var matches: {
        const query = filter.trim().toLowerCase()
        if (query.length === 0)
            return rows
        return rows.filter(row => row.kind !== "note"
            && [row.title, row.subtitle || "", row.detail || ""].join(" ").toLowerCase().indexOf(query) >= 0)
    }

    signal picked(string id)
    signal closed

    function reset(): void {
        filter = ""
        hovering = false
        const current = (initialHighlight ? rows.find(row => row.id === initialHighlight) : null)
            || rows.find(row => row.current) || rows.find(row => row.kind !== "note")
        highlighted = current ? current.id : ""
        sync()
        if (list.currentIndex >= 0)
            list.positionViewAtIndex(list.currentIndex, ListView.Contain)
        if (filters)
            field.forceActiveFocus()
        else
            forceActiveFocus()
    }
    function highlightFirst(): void {
        const first = matches.find(row => row.kind !== "note")
        hovering = false
        highlighted = first ? first.id : ""
    }
    function move(step: int): void {
        const choices = matches.filter(row => row.kind !== "note")
        if (choices.length === 0)
            return
        let index = choices.findIndex(row => row.id === highlighted)
        if (index < 0)
            index = step > 0 ? -1 : 0
        hovering = false
        highlighted = choices[(index + step + choices.length) % choices.length].id
    }
    function sync(): void {
        list.currentIndex = matches.findIndex(row => row.id === highlighted && row.kind !== "note")
    }
    function pick(): void {
        if (matches.some(row => row.id === highlighted && row.kind !== "note"))
            picked(highlighted)
    }

    implicitWidth: listWidth
    implicitHeight: (filters ? 36 : 0) + list.height + 10
    Accessible.role: Accessible.List

    onHighlightedChanged: sync()
    onFilterChanged: highlightFirst()
    onMatchesChanged: {
        if (!matches.some(row => row.id === highlighted && row.kind !== "note"))
            highlightFirst()
        Qt.callLater(sync)
    }

    Keys.onUpPressed: move(-1)
    Keys.onDownPressed: move(1)
    Keys.onReturnPressed: pick()
    Keys.onEnterPressed: pick()
    Keys.onEscapePressed: {
        if (filter.length > 0)
            filter = ""
        else
            closed()
    }
    Keys.onPressed: event => {
        if (!field.activeFocus && event.text.length > 0 && event.text >= " " && event.text !== "\u007f"
                && !(event.modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier))
                && (event.text !== " " || filter.length > 0)) {
            field.insert(field.length, event.text)
            field.forceActiveFocus()
            event.accepted = true
        }
    }

    KTextField {
        id: field
        visible: root.filters
        x: 8
        y: 8
        width: root.width - 16
        height: 28
        compact: true
        leftPadding: 29
        placeholderText: qsTr("Type to find")
        Accessible.name: placeholderText
        Keys.onDownPressed: root.move(1)
        Keys.onUpPressed: root.move(-1)
        onAccepted: root.pick()

        KIcon {
            x: 10
            anchors.verticalCenter: parent.verticalCenter
            width: KodosiTheme.scaled(12)
            height: width
            name: "search"
            color: KodosiTheme.inkFaint
        }
    }
    ListView {
        id: list

        x: 6
        y: (root.filters ? 36 : 0) + 5
        width: root.width - 12
        height: Math.min(Math.max(root.subfolders ? root.rows.length : root.matches.length, 1), root.visibleRows) * (root.rowHeight + 2)
        spacing: 2
        clip: true
        interactive: root.matches.length > root.visibleRows
        layer.enabled: interactive && GraphicsInfo.api === GraphicsInfo.Software
        boundsBehavior: Flickable.StopAtBounds
        model: root.matches
        currentIndex: -1
        ScrollBar.vertical: KScrollBar {}
        highlightFollowsCurrentItem: true
        highlightMoveDuration: root.hovering ? KodosiTheme.motionSnappy : 0
        highlightResizeDuration: 0
        highlight: SelectionPill {}

        PlainLabel {
            visible: root.matches.length === 0
            width: list.width
            height: root.rowHeight
            horizontalAlignment: Text.AlignHCenter
            verticalAlignment: Text.AlignVCenter
            text: root.subfolders && root.rows.length === 0 ? qsTr("No subfolders") : qsTr("Nothing matches")
            color: KodosiTheme.inkFaint
            font.pixelSize: KodosiTheme.fontFootnote
        }

        delegate: Item {
            id: row

            required property var modelData
            required property int index
            readonly property bool note: modelData.kind === "note"

            width: ListView.view.width
            height: root.rowHeight
            Accessible.role: note ? Accessible.StaticText : Accessible.ListItem
            Accessible.name: [modelData.title, modelData.subtitle || "", modelData.detail || "", modelData.usage ? modelData.usage.spoken : ""]
                .filter(part => part.length > 0).join(", ")
            Accessible.selected: modelData.current === true
            Accessible.onPressAction: {
                if (!row.note)
                    root.picked(modelData.id)
            }

            Row {
                x: 10
                anchors.verticalCenter: parent.verticalCenter
                spacing: 10

                KIcon {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: root.subfolders
                    width: KodosiTheme.scaled(16)
                    height: width
                    name: "folder"
                    color: KodosiTheme.inkMuted
                }
                IconTile {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: row.modelData.icon === "folder"
                    iconName: "folder"
                    tint: KodosiTheme.tileTeal
                    size: 26
                }
                IconTile {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: row.modelData.icon === "device"
                    iconName: row.modelData.glyph || "machines"
                    tint: KodosiTheme.tileGraphite
                    size: 26
                }
                AccountMark {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: row.modelData.icon === "account"
                    initial: row.modelData.initial || ""
                    key: row.modelData.key || ""
                    signedIn: row.modelData.signedIn === true
                    usage: row.modelData.usage ?? null
                    loading: row.modelData.loadsUsage === true
                    tint: row.modelData.tint ?? Identity.personTint(row.modelData.key || "")
                    size: 26
                }
                SlotMark {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: row.modelData.icon === "slot"
                    glyph: row.modelData.glyph || ""
                    round: row.modelData.glyph !== "folder"
                    size: 26
                }
                Column {
                    anchors.verticalCenter: parent.verticalCenter
                    width: list.width - 20 - (root.subfolders ? KodosiTheme.scaled(16) + 10 : row.modelData.icon ? 36 : 0) - (check.visible ? 22 : 0) - (detail.visible ? detail.width + 8 : 0)
                        - (percent.visible ? percent.width + 8 : 0)
                    spacing: 1

                    ShimmerText {
                        width: parent.width
                        text: row.modelData.title
                        active: row.modelData.working === true
                        color: row.modelData.kind === "action" ? KodosiTheme.accentStrong : row.note ? KodosiTheme.inkFaint : KodosiTheme.ink
                        font.pixelSize: KodosiTheme.fontBody
                        font.weight: Font.Medium
                        elide: Text.ElideRight
                    }
                    PlainLabel {
                        width: parent.width
                        visible: !!row.modelData.subtitle
                        text: row.modelData.subtitle || ""
                        color: !row.modelData.icon ? KodosiTheme.inkFaint : KodosiTheme.inkMuted
                        font.family: !row.modelData.icon || row.modelData.icon === "folder" ? "monospace" : Application.font.family
                        font.pixelSize: !row.modelData.icon ? KodosiTheme.fontCaption : KodosiTheme.fontFootnote
                        elide: Text.ElideMiddle
                    }
                }
            }
            PlainLabel {
                id: percent

                readonly property string level: row.modelData.usage ? row.modelData.usage.level : ""

                anchors.right: check.visible ? check.left : parent.right
                anchors.rightMargin: check.visible ? 8 : 10
                anchors.verticalCenter: parent.verticalCenter
                visible: !!row.modelData.usage
                text: row.modelData.usage ? row.modelData.usage.used + "%" : ""
                color: level === "reached" ? KodosiTheme.danger : level === "near" ? KodosiTheme.caution : KodosiTheme.inkFaint
                font.family: "monospace"
                font.pixelSize: KodosiTheme.fontCaption
            }
            PlainLabel {
                id: detail

                anchors.right: check.visible ? check.left : parent.right
                anchors.rightMargin: check.visible ? 8 : 10
                anchors.verticalCenter: parent.verticalCenter
                visible: !!row.modelData.detail
                width: Math.min(implicitWidth, 130)
                text: row.modelData.detail || ""
                color: KodosiTheme.inkFaint
                font.family: "monospace"
                font.pixelSize: KodosiTheme.fontCaption
                elide: Text.ElideMiddle
            }
            KIcon {
                id: check

                anchors.right: parent.right
                anchors.rightMargin: 10
                anchors.verticalCenter: parent.verticalCenter
                visible: row.modelData.current === true || root.subfolders
                width: KodosiTheme.scaled(13)
                height: KodosiTheme.scaled(13)
                name: root.subfolders ? "chevron-right" : "check"
                color: root.subfolders ? KodosiTheme.inkFaint : KodosiTheme.accentStrong
            }
            MouseArea {
                anchors.fill: parent
                enabled: !row.note
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onEntered: {
                    root.hovering = true
                    root.highlighted = row.modelData.id
                }
                onClicked: root.picked(row.modelData.id)
            }
        }
    }
}
