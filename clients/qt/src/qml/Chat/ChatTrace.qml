pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

Column {
    id: root

    required property Look look
    required property var line
    required property bool available
    readonly property bool reasoning: line.kind === "reasoning"
    readonly property bool sourcesKind: line.kind === "sources"
    readonly property string rowId: line.id || ""
    readonly property var outputs: line.outputs || []
    readonly property var sourcesList: line.sources || []
    property bool open: false
    property bool outputOpen: false
    property bool userCollapsed: false
    readonly property bool reasoningShown: open || (line.live === true && !userCollapsed)

    signal toggleRequested
    signal fileRequested(string key)
    signal linkActivated(string link)
    signal held()

    onRowIdChanged: {
        outputOpen = false
        userCollapsed = false
    }
    onOpenChanged: {
        if (open && line.kind === "canvasFile" && outputs.length > 0)
            outputOpen = true
    }

    topPadding: 4
    spacing: 2

    component TraceKey: AbstractButton {
        id: key

        property string glyph
        property string detail: ""
        property bool downwards: false
        property bool opensFile: false

        width: Math.min(root.width, implicitWidth)
        implicitWidth: face.implicitWidth + 8
        implicitHeight: Math.max(face.implicitHeight + 4, KodosiTheme.scaled(24))
        hoverEnabled: true
        activeFocusOnTab: enabled
        Accessible.name: text
        Accessible.description: detail
        ToolTip.visible: hovered && detail.length > 0
        ToolTip.text: detail
        ToolTip.delay: Tip.delay
        leftPadding: 3
        rightPadding: 3
        background: Rectangle {
            radius: KodosiTheme.radiusXs
            color: key.hovered && key.enabled ? root.look.raised : "transparent"
            border.width: key.visualFocus ? 1 : 0
            border.color: root.look.accentStrong
        }
        contentItem: RowLayout {
            id: face

            spacing: 6
            Loader {
                Layout.preferredWidth: KodosiTheme.scaled(key.opensFile ? 16 : 14)
                Layout.preferredHeight: Layout.preferredWidth
                active: key.visible
                sourceComponent: key.opensFile ? logo : symbol
                Component {
                    id: logo
                    Image {
                        source: "qrc:/qt/qml/Kodosi/qml/assets/kodosi-mark.png"
                        fillMode: Image.PreserveAspectFit
                        mipmap: true
                        Accessible.ignored: true
                    }
                }
                Component {
                    id: symbol
                    KIcon {
                        name: key.glyph
                        color: root.look.inkMuted
                        rotation: key.downwards ? 90 : 0
                        Accessible.ignored: true
                    }
                }
            }
            PlainLabel {
                visible: key.text.length > 0
                Layout.fillWidth: true
                text: key.text
                color: key.hovered && key.enabled ? root.look.ink : root.look.inkMuted
                font.pixelSize: KodosiTheme.fontFootnote
                elide: Text.ElideMiddle
            }
            Loader {
                active: key.opensFile && key.enabled && key.visible
                visible: active
                Layout.preferredWidth: KodosiTheme.scaled(11)
                Layout.preferredHeight: Layout.preferredWidth
                sourceComponent: KIcon { name: "open"; color: root.look.inkMuted; Accessible.ignored: true }
            }
        }
    }

    TraceKey {
        visible: root.reasoning
        glyph: "disclosure"
        downwards: root.reasoningShown
        text: root.line.live ? qsTr("Thinking") : root.line.seconds >= 0
            ? qsTranslate("DosiThread", "Thought for %1s").arg(root.line.seconds) : qsTr("Thought")
        Accessible.checkable: true
        Accessible.checked: root.reasoningShown
        onClicked: {
            if (root.line.live === true && !root.open) {
                root.userCollapsed = !root.userCollapsed
            } else {
                root.userCollapsed = root.open
                root.toggleRequested()
            }
        }
    }
    Loader {
        width: root.width
        active: root.reasoning && root.reasoningShown
        visible: active
        sourceComponent: Well {
            width: root.width
            height: Math.min(160, reasonFlick.contentHeight + 18)
            look: root.look

            Flickable {
                id: reasonFlick
                anchors.fill: parent
                anchors.margins: 9
                contentWidth: width
                contentHeight: reasonText.implicitHeight
                clip: true
                boundsBehavior: Flickable.StopAtBounds
                ScrollBar.vertical: KScrollBar {}

                KReadOnlyText {
                    id: reasonText
                    width: reasonFlick.width
                    text: root.line.text || ""
                    color: root.look.inkMuted
                    font.pixelSize: KodosiTheme.fontFootnote
                    selectionColor: root.look.accent
                }
            }
        }
    }
    Loader {
        active: root.line.kind === "canvasFile"
        visible: active
        width: root.width
        sourceComponent: Row {
            id: fileBar
            spacing: 8
            TraceKey {
                width: Math.min(implicitWidth, Math.max(0, fileBar.width - disclosure.width - (disclosure.active ? fileBar.spacing : 0)))
                opensFile: true
                enabled: root.available
                Accessible.role: root.available ? Accessible.Button : Accessible.StaticText
                Accessible.name: root.available ? qsTr("Open %1 on canvas").arg(root.line.name || "") : (root.line.name || "")
                text: root.line.name || ""
                onClicked: root.fileRequested(root.line.key)
            }
            Loader {
                id: disclosure
                active: root.outputs.length > 0
                visible: active
                sourceComponent: AbstractButton {
                    id: detBtn
                    implicitWidth: detLabel.implicitWidth + 12
                    implicitHeight: KodosiTheme.scaled(24)
                    hoverEnabled: true
                    activeFocusOnTab: true
                    Accessible.role: Accessible.Button
                    Accessible.name: root.outputOpen ? qsTranslate("DosiSteps", "Hide the output") : qsTranslate("DosiSteps", "Show the output")
                    Accessible.checkable: true
                    Accessible.checked: root.outputOpen
                    onClicked: {
                        root.held()
                        root.outputOpen = !root.outputOpen
                    }
                    background: Rectangle {
                        radius: KodosiTheme.radiusXs
                        color: detBtn.hovered ? root.look.raised : "transparent"
                    }
                    contentItem: PlainLabel {
                        id: detLabel
                        anchors.centerIn: parent
                        text: root.outputOpen ? qsTr("Hide") : qsTr("Details")
                        color: root.look.inkFaint
                        font.pixelSize: KodosiTheme.fontCaption
                    }
                }
            }
        }
    }
    Repeater {
        model: root.outputOpen ? root.outputs : []
        CodeWell {
            required property string modelData
            width: root.width
            output: modelData
            look: root.look
        }
    }
    // Quiet borderless collapsible references (only shown when external web sources exist!)
    TraceKey {
        visible: root.sourcesKind && root.sourcesList.length > 0
        glyph: "link"
        downwards: root.open
        text: qsTr("%n references", "", root.sourcesList.length)
        Accessible.checkable: true
        Accessible.checked: root.open
        onClicked: root.toggleRequested()
    }
    Loader {
        active: root.sourcesKind && root.open && root.sourcesList.length > 0
        visible: active
        width: root.width
        sourceComponent: Item {
            width: root.width
            implicitHeight: srcCol.implicitHeight

            Rectangle {
                x: 4
                width: 1
                height: srcCol.implicitHeight
                color: root.look.hairline
            }
            Column {
                id: srcCol
                x: 14
                width: parent.width - 14
                spacing: 2

                Repeater {
                    model: root.sourcesList

                    AbstractButton {
                        id: srcRow
                        required property var modelData
                        readonly property string url: modelData.url || ""
                        readonly property bool validWeb: /^https?:\/\//i.test(url)
                        readonly property string host: {
                            const m = url.match(/^https?:\/\/(?:www\.)?([^\/?#]+)/i)
                            return m ? m[1] : ""
                        }
                        width: srcCol.width
                        implicitHeight: KodosiTheme.scaled(24)
                        enabled: validWeb
                        hoverEnabled: true
                        activeFocusOnTab: validWeb
                        Accessible.role: validWeb ? Accessible.Link : Accessible.StaticText
                        Accessible.name: modelData.label || url
                        onClicked: root.linkActivated(url)
                        background: Rectangle {
                            radius: KodosiTheme.radiusXs
                            color: srcRow.hovered && srcRow.validWeb ? root.look.raised : "transparent"
                        }
                        contentItem: RowLayout {
                            spacing: 8
                            PlainLabel {
                                Layout.fillWidth: true
                                text: srcRow.modelData.label || srcRow.url
                                color: srcRow.validWeb ? root.look.ink : root.look.inkMuted
                                font.pixelSize: KodosiTheme.fontFootnote
                                elide: Text.ElideRight
                            }
                            PlainLabel {
                                visible: srcRow.host.length > 0
                                text: srcRow.host
                                color: root.look.inkFaint
                                font.family: "monospace"
                                font.pixelSize: KodosiTheme.fontCaption
                            }
                        }
                    }
                }
            }
        }
    }
}
