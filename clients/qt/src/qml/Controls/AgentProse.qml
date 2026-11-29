pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

Column {
    id: root

    property var blocks: []
    property bool live: false
    property Look look: KodosiTheme.look

    signal linkActivated(string link)

    // A heading starts a part, the items of a list stay together, and other blocks stand apart.
    function space(block: var, before: var): real {
        if (!before)
            return 0
        if (block.kind === "heading")
            return block.level < 3 ? 18 : 14
        if (before.kind === "heading")
            return 6
        const lists = block.lists || []
        const earlier = before.lists || []
        // A list of numbers that follows a list of bullets is another list.
        return lists.length > 0 && earlier.length > 0 && (lists[0] > 0) === (earlier[0] > 0) ? 5 : 10
    }
    // A table keeps the widths of its widest cells while they fit. A wider table first wraps its
    // wide columns, and scrolls sideways only when its columns would get too narrow to read.
    function columnWidths(ideal: var, room: real): var {
        if (room <= 0 || ideal.reduce((sum, each) => sum + each, 0) <= room)
            return ideal
        const widths = ideal.slice()
        let left = room
        let waiting = ideal.length
        const narrowFirst = ideal.map((each, column) => column).sort((first, second) => ideal[first] - ideal[second])
        for (const column of narrowFirst) {
            widths[column] = Math.min(ideal[column], Math.floor(left / waiting))
            left -= widths[column]
            waiting -= 1
        }
        if (widths.every((each, column) => each >= Math.min(ideal[column], 96)))
            return widths
        return ideal.map(each => Math.min(each, 240))
    }

    Accessible.role: Accessible.StaticText

    FontMetrics {
        id: body

        font.pixelSize: KodosiTheme.fontBody
    }
    Models.KeyedList {
        id: shown
        key: "key"
        values: root.blocks
    }
    Repeater {
        model: shown

        delegate: Item {
            id: block

            required property var modelData
            required property int index
            readonly property var before: index > 0 ? (root.blocks[index - 1] ?? null) : null
            readonly property bool last: index === shown.count - 1
            readonly property int quote: modelData.quote || 0
            readonly property var lists: modelData.lists || []
            readonly property string mark: modelData.mark || ""
            readonly property bool textual: modelData.kind !== "code" && modelData.kind !== "table" && modelData.kind !== "rule"
            readonly property real above: root.space(modelData, before)
            // The marks of a list stand on the first line of the words.
            readonly property real firstBaseline: textual ? ((content.item as Item)?.baselineOffset ?? body.ascent) : body.ascent

            width: root.width
            implicitHeight: above + content.height

            Repeater {
                model: block.quote

                // The bar of a quote goes on through the space between its blocks.
                Rectangle {
                    required property int index

                    x: index * 14
                    y: (block.before?.quote ?? 0) > index ? 0 : block.above
                    width: 2
                    height: block.height - y
                    radius: 1
                    color: root.look.hairline
                    Accessible.ignored: true
                }
            }
            Row {
                id: marks

                x: block.quote * 14
                y: block.above

                Repeater {
                    model: block.lists

                    // As wide as the longest number of its list, so the words of every item start at one line.
                    Item {
                        id: listColumn

                        required property int modelData
                        required property int index
                        readonly property bool marked: index === block.lists.length - 1

                        width: Math.ceil(digits.advanceWidth) + 6
                        height: body.height

                        TextMetrics {
                            id: digits

                            font.pixelSize: KodosiTheme.fontBody
                            font.features: { "tnum": 1 }
                            text: "0".repeat(Math.max(listColumn.modelData, 1)) + "."
                        }
                        Text {
                            anchors.right: parent.right
                            anchors.rightMargin: 6
                            y: block.firstBaseline - baselineOffset
                            visible: listColumn.marked && (block.mark === "bullet" || block.mark === "number")
                            text: block.mark === "number" ? block.modelData.number + "." : listColumn.index % 2 === 0 ? "•" : "◦"
                            color: block.mark === "number" ? root.look.inkMuted : root.look.inkFaint
                            font.pixelSize: KodosiTheme.fontBody
                            font.features: { "tnum": 1 }
                            Accessible.ignored: block.mark !== "number"
                        }
                        KIcon {
                            anchors.right: parent.right
                            anchors.rightMargin: 6
                            y: block.firstBaseline - body.ascent + (body.height - height) / 2
                            width: KodosiTheme.scaled(12)
                            height: width
                            visible: listColumn.marked && (block.mark === "done" || block.mark === "todo")
                            name: block.mark === "done" ? "box-check" : "box"
                            color: block.mark === "done" ? root.look.inkMuted : root.look.inkFaint
                            Accessible.role: Accessible.Graphic
                            Accessible.name: block.mark === "done" ? qsTr("Completed") : qsTr("Not completed")
                        }
                    }
                }
            }
            Loader {
                id: content

                x: marks.x + marks.width
                y: block.above
                width: block.width - x
                sourceComponent: block.modelData.kind === "heading" ? headingView
                    : block.modelData.kind === "code" ? codeView
                    : block.modelData.kind === "table" ? tableView
                    : block.modelData.kind === "rule" ? ruleView : wordsView
            }

            Component {
                id: wordsView

                Item {
                    implicitHeight: Math.max(words.implicitHeight, 18)
                    baselineOffset: words.baselineOffset

                    TextEdit {
                        id: words

                        width: Math.min(implicitWidth, parent.width - (block.last && root.live ? 12 : 0))
                        text: Prose.styled(block.modelData.html || "", root.look)
                        textFormat: TextEdit.RichText
                        readOnly: true
                        selectByMouse: true
                        wrapMode: TextEdit.Wrap
                        color: block.quote > 0 ? root.look.inkMuted : root.look.ink
                        font.pixelSize: KodosiTheme.fontBody
                        selectionColor: root.look.accent
                        selectedTextColor: root.look.accentInk
                        Accessible.name: getText(0, length)
                        onLinkActivated: link => root.linkActivated(link)

                        HoverHandler { cursorShape: words.hoveredLink.length > 0 ? Qt.PointingHandCursor : Qt.IBeamCursor }
                    }
                    CursorBlock {
                        readonly property rect end: words.positionToRectangle(words.length)

                        x: Math.min(end.x + 3, parent.width - width)
                        y: end.y + Math.max(0, (end.height - height) / 2)
                        width: 6
                        height: 14
                        blinks: visible
                        color: root.look.accent
                        visible: block.last && root.live
                    }
                }
            }
            Component {
                id: headingView

                TextEdit {
                    id: title

                    readonly property int level: block.modelData.level || 1

                    text: Prose.styled(block.modelData.html || "", root.look)
                    textFormat: TextEdit.RichText
                    readOnly: true
                    selectByMouse: true
                    wrapMode: TextEdit.Wrap
                    color: root.look.ink
                    font.pixelSize: title.level === 1 ? KodosiTheme.scaled(17) : title.level === 2 ? KodosiTheme.fontHeadline : KodosiTheme.fontBody
                    font.weight: Font.DemiBold
                    selectionColor: root.look.accent
                    selectedTextColor: root.look.accentInk
                    Accessible.role: Accessible.Heading
                    Accessible.name: getText(0, length)
                    onLinkActivated: link => root.linkActivated(link)

                    HoverHandler { cursorShape: title.hoveredLink.length > 0 ? Qt.PointingHandCursor : Qt.IBeamCursor }
                }
            }
            Component {
                id: codeView

                Item {
                    id: codeBlock

                    property bool copied: false

                    implicitHeight: bar.height + 1 + view.height

                    Well {
                        anchors.fill: parent
                        radius: KodosiTheme.radiusMd
                        look: root.look
                    }
                    Item {
                        id: bar

                        width: parent.width
                        height: KodosiTheme.scaled(28)

                        Text {
                            x: 10
                            anchors.verticalCenter: parent.verticalCenter
                            width: Math.max(0, key.x - x - 6)
                            text: block.modelData.language || ""
                            elide: Text.ElideRight
                            color: root.look.inkFaint
                            font.family: "monospace"
                            font.pixelSize: KodosiTheme.fontCaption
                        }
                        KIconButton {
                            id: key

                            x: parent.width - width - 4
                            anchors.verticalCenter: parent.verticalCenter
                            glyph: codeBlock.copied ? "check" : "copy"
                            size: KodosiTheme.scaled(22)
                            active: codeBlock.copied
                            terminalLook: root.look
                            // A click leaves the focus where it was, such as in the composer; Tab still reaches the key.
                            focusPolicy: Qt.TabFocus
                            objectName: "chat.code.copy"
                            Accessible.id: objectName
                            Accessible.name: qsTr("Copy")
                            Accessible.description: codeBlock.copied ? qsTr("Copied") : ""
                            ToolTip.text: codeBlock.copied ? qsTr("Copied") : qsTr("Copy")
                            onClicked: {
                                Models.DesktopFiles.copyText(block.modelData.text || "")
                                codeBlock.copied = true
                                settle.restart()
                            }
                        }
                    }
                    Rectangle {
                        x: 1
                        y: bar.height
                        width: parent.width - 2
                        height: 1
                        color: root.look.hairline
                        Accessible.ignored: true
                    }
                    Flickable {
                        id: view

                        y: bar.height + 1
                        width: parent.width
                        height: lines.implicitHeight + 18
                        contentWidth: lines.implicitWidth + 20
                        contentHeight: height
                        interactive: contentWidth > width
                        flickableDirection: Flickable.HorizontalFlick
                        boundsBehavior: Flickable.StopAtBounds
                        clip: true

                        TextEdit {
                            id: lines

                            x: 10
                            y: 9
                            text: block.modelData.text || ""
                            textFormat: TextEdit.PlainText
                            readOnly: true
                            selectByMouse: true
                            color: root.look.ink
                            font.family: "monospace"
                            font.pixelSize: KodosiTheme.fontCaption
                            selectionColor: root.look.accent
                            selectedTextColor: root.look.accentInk
                        }
                    }
                    Timer {
                        id: settle

                        interval: 2000
                        onTriggered: codeBlock.copied = false
                    }
                }
            }
            Component {
                id: tableView

                Item {
                    id: grid

                    readonly property var sides: block.modelData.sides || []
                    readonly property var rows: {
                        const rows = [block.modelData.header || []]
                        for (const row of block.modelData.rows || [])
                            rows.push(row)
                        return rows
                    }
                    readonly property var cells: {
                        const cells = []
                        for (let row = 0; row < rows.length; ++row) {
                            for (let column = 0; column < rows[row].length; ++column)
                                cells.push({ html: rows[row][column], row: row, column: column })
                        }
                        return cells
                    }
                    readonly property var ideal: {
                        const ideal = []
                        for (let column = 0; column < sides.length; ++column)
                            ideal.push(0)
                        for (let index = 0; index < cellViews.count; ++index) {
                            const view = cellViews.itemAt(index) as Cell
                            const cell = cells[index]
                            if (view && cell && cell.column < ideal.length)
                                ideal[cell.column] = Math.max(ideal[cell.column], Math.min(view.ideal, 420))
                        }
                        return ideal
                    }
                    readonly property var widths: root.columnWidths(ideal, width)
                    readonly property var heights: {
                        const heights = []
                        for (let row = 0; row < rows.length; ++row)
                            heights.push(0)
                        for (let index = 0; index < cellViews.count; ++index) {
                            const view = cellViews.itemAt(index) as Cell
                            const cell = cells[index]
                            if (view && cell)
                                heights[cell.row] = Math.max(heights[cell.row], Math.ceil(view.implicitHeight))
                        }
                        return heights
                    }
                    readonly property var lefts: {
                        const lefts = [0]
                        for (const columnWidth of widths)
                            lefts.push(lefts[lefts.length - 1] + columnWidth)
                        return lefts
                    }
                    readonly property var tops: {
                        const tops = [0]
                        for (const rowHeight of heights)
                            tops.push(tops[tops.length - 1] + rowHeight)
                        return tops
                    }

                    implicitHeight: frame.height

                    Flickable {
                        width: parent.width
                        height: frame.height
                        contentWidth: frame.width
                        contentHeight: frame.height
                        interactive: contentWidth > width
                        flickableDirection: Flickable.HorizontalFlick
                        boundsBehavior: Flickable.StopAtBounds
                        clip: true

                        Item {
                            id: frame

                            width: grid.lefts[grid.lefts.length - 1]
                            height: grid.tops[grid.tops.length - 1]

                            Rectangle {
                                anchors.fill: parent
                                radius: KodosiTheme.radiusMd
                                color: root.look.surface
                            }
                            Rectangle {
                                width: parent.width
                                height: grid.heights[0] ?? 0
                                topLeftRadius: KodosiTheme.radiusMd
                                topRightRadius: KodosiTheme.radiusMd
                                // The step of the band that stands out from the table's surface in each look.
                                color: root.look.dark ? root.look.bandSelected : root.look.band
                            }
                            Repeater {
                                model: Math.max(0, grid.rows.length - 1)

                                Rectangle {
                                    required property int index

                                    y: grid.tops[index + 1] ?? 0
                                    width: frame.width
                                    height: 1
                                    color: root.look.hairline
                                    Accessible.ignored: true
                                }
                            }
                            Repeater {
                                id: cellViews

                                model: grid.cells

                                Cell {
                                    required property var modelData

                                    x: grid.lefts[modelData.column] ?? 0
                                    y: grid.tops[modelData.row] ?? 0
                                    width: grid.widths[modelData.column] || ideal
                                    html: modelData.html
                                    side: grid.sides[modelData.column] || "start"
                                    title: modelData.row === 0
                                    look: root.look
                                    onLinkActivated: link => root.linkActivated(link)
                                }
                            }
                            Rectangle {
                                anchors.fill: parent
                                radius: KodosiTheme.radiusMd
                                color: "transparent"
                                border.width: 1
                                border.color: root.look.hairline
                                Accessible.ignored: true
                            }
                        }
                    }
                }
            }
            Component {
                id: ruleView

                Item {
                    implicitHeight: 9
                    Accessible.ignored: true

                    Rectangle {
                        y: 4
                        width: parent.width
                        height: 1
                        color: root.look.hairline
                    }
                }
            }
        }
    }

    component Cell: Text {
        id: cell

        property string html: ""
        property string side: "start"
        property bool title: false
        property Look look: KodosiTheme.look
        readonly property real ideal: Math.ceil(unwrapped.implicitWidth) + 1

        leftPadding: 10
        rightPadding: 10
        topPadding: 6
        bottomPadding: 6
        text: Prose.styled(html, look)
        textFormat: Text.RichText
        wrapMode: Text.Wrap
        horizontalAlignment: side === "end" ? Text.AlignRight : side === "center" ? Text.AlignHCenter : Text.AlignLeft
        color: look.ink
        linkColor: look.accentStrong
        font.pixelSize: KodosiTheme.fontBody
        font.weight: title ? Font.DemiBold : Font.Normal

        HoverHandler { cursorShape: cell.hoveredLink.length > 0 ? Qt.PointingHandCursor : Qt.ArrowCursor }

        // Measures the cell with no wrapping, so that its column can take that width.
        Text {
            id: unwrapped

            visible: false
            leftPadding: cell.leftPadding
            rightPadding: cell.rightPadding
            text: cell.text
            textFormat: Text.RichText
            font: cell.font
        }
    }
}
