pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Item {
    id: root

    objectName: "stage"
    Accessible.id: objectName
    Accessible.role: Accessible.Pane
    Accessible.name: qsTr("Session stage, %1").arg(terminalCountText)
    Accessible.description: overflowAccessibilityDescription

    signal inspectSessionRequested(string sessionId)
    signal shareSessionRequested(string sessionId)
    signal resumeRequested()
    signal devicesRequested()
    property bool interactionEnabled: true
    property bool dividerDragging: false
    property bool terminalFocusPending: false
    property bool overflowUpdatePending: false
    property bool leaving: false
    property bool verticalOverflow: false
    property var terminalTiles: []
    readonly property bool hasStage:
        Models.DesktopState.stagedSessionIds.length > 0
    readonly property bool focusMode:
        Models.DesktopState.stageLayoutMode
            === Models.DesktopState.Focus
    readonly property bool catalogLoading:
        Models.Sessions.authorityState === Models.Sessions.Loading
            && Models.Sessions.count === 0
    readonly property bool catalogFailed:
        Models.Sessions.authorityState === Models.Sessions.Failed
            && Models.Sessions.count === 0
    readonly property int terminalCount:
        Models.DesktopState.stagedSessionIds.length
    readonly property string terminalCountText:
        qsTr("%n sessions", "", terminalCount)
    readonly property string overflowAccessibilityDescription:
        verticalOverflow ? qsTr("Scroll for more sessions") : ""

    function focusSelectedTerminal(): void {
        if (!interactionEnabled || !stageFlick.visible)
            return
        const selected = Models.DesktopState.selectedSessionId
        for (let index = 0; index < terminalTiles.length; ++index) {
            const tile = terminalTiles[index]
            if (tile && tile.visible && tile.sessionId === selected) {
                tile.forceTerminalFocus()
                return
            }
        }
    }

    function focusLauncher(): bool {
        return !hasStage && overview.focusLauncher()
    }

    function registerTerminalTile(tile: Item): void {
        if (!tile || terminalTiles.indexOf(tile) >= 0)
            return
        const next = terminalTiles.slice()
        next.push(tile)
        terminalTiles = next
        scheduleTerminalFocus()
    }

    function unregisterTerminalTile(tile: Item): void {
        const index = terminalTiles.indexOf(tile)
        if (index < 0)
            return
        const next = terminalTiles.slice()
        next.splice(index, 1)
        terminalTiles = next
        scheduleTerminalFocus()
    }

    function scheduleTerminalFocus(): void {
        if (!interactionEnabled || terminalFocusPending || leaving)
            return
        terminalFocusPending = true
        Qt.callLater(function() {
            terminalFocusPending = false
            focusSelectedTerminal()
        })
    }

    function scheduleVerticalOverflowUpdate(): void {
        if (overflowUpdatePending || leaving)
            return
        overflowUpdatePending = true
        Qt.callLater(function() {
            overflowUpdatePending = false
            verticalOverflow = !focusMode
                && stageFlick.visible
                && stageFlick.contentHeight > stageFlick.height
        })
    }

    onFocusModeChanged: {
        if (focusMode) {
            stageFlick.contentY = 0
            verticalOverflow = false
        } else {
            scheduleVerticalOverflowUpdate()
        }
        scheduleTerminalFocus()
    }
    onInteractionEnabledChanged: {
        if (interactionEnabled)
            scheduleTerminalFocus()
    }
    Component.onCompleted: {
        scheduleTerminalFocus()
        scheduleVerticalOverflowUpdate()
    }
    Component.onDestruction: leaving = true

    Connections {
        target: Models.DesktopState

        function onSelectedSessionIdChanged() {
            root.scheduleTerminalFocus()
        }
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 6
        spacing: 0

        Item {
            id: stageViewport
            Layout.fillWidth: true
            Layout.fillHeight: true

            Binding {
                target: Models.SessionTiling
                property: "viewportWidth"
                value: stageFlick.width
            }
            Binding {
                target: Models.SessionTiling
                property: "viewportHeight"
                value: stageViewport.height
            }
            Binding {
                target: Models.SessionTiling
                property: "accessibilityTextScale"
                value: Math.max(
                    1,
                    stageFontMetrics.height / 16)
            }

            FontMetrics {
                id: stageFontMetrics
            }

            Flickable {
                id: stageFlick
                objectName: "stage.scroll"
                Accessible.id: objectName
                Accessible.role: Accessible.Pane
                Accessible.name: qsTr("Session grid, %1").arg(
                    root.terminalCountText)
                Accessible.description:
                    root.overflowAccessibilityDescription
                anchors.top: parent.top
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                anchors.rightMargin: root.verticalOverflow
                    ? stageScrollBar.width
                    : 0
                visible: root.hasStage
                    && !root.catalogLoading
                    && !root.catalogFailed
                clip: true
                contentWidth: width
                contentHeight: Models.SessionTiling.contentHeight
                boundsBehavior: Flickable.StopAtBounds
                interactive: !root.focusMode
                    && !root.dividerDragging
                onContentHeightChanged:
                    root.scheduleVerticalOverflowUpdate()
                onHeightChanged:
                    root.scheduleVerticalOverflowUpdate()
                onVisibleChanged:
                    root.scheduleVerticalOverflowUpdate()
                onContentYChanged: {
                    if (root.focusMode && contentY !== 0)
                        contentY = 0
                }

                Item {
                    id: stageContent
                    width: stageFlick.width
                    height: stageFlick.contentHeight

                    Repeater {
                        objectName: "stage.entries"
                        Accessible.id: objectName
                        model: Models.SessionTiling

                        delegate: Models.AccessibilityScope {
                            id: layoutEntry

                            required property int entryType
                            required property string stableId
                            required property string sessionId
                            required property real layoutX
                            required property real layoutY
                            required property real layoutWidth
                            required property real layoutHeight
                            required property bool entryVisible
                            required property int orientation
                            required property real percentage

                            objectName: "stage.entry." + stableId
                            Accessible.id: objectName
                            x: layoutX
                            y: layoutY
                            width: layoutWidth
                            height: layoutHeight
                            visible: entryVisible
                            suppressed: !root.interactionEnabled || !entryVisible

                            Loader {
                                anchors.fill: parent
                                active: true
                                onLoaded: {
                                    if (layoutEntry.entryType
                                            === Models.SessionTiling.Tile)
                                        root.registerTerminalTile(item)
                                    root.scheduleTerminalFocus()
                                }
                                Component.onDestruction:
                                    root.unregisterTerminalTile(item)
                                sourceComponent:
                                    layoutEntry.entryType === Models.SessionTiling.Tile
                                    ? tileComponent
                                    : dividerComponent
                            }

                            Component {
                                id: tileComponent

                                Item {
                                    id: cell

                                    readonly property string sessionId: layoutEntry.sessionId
                                    readonly property string canvasId: root.visible && Models.DesktopState.canvasSessionId === sessionId ? sessionId : ""

                                    function forceTerminalFocus(): void {
                                        terminalTile.forceTerminalFocus()
                                    }

                                    CanvasStage {
                                        id: pair

                                        anchors.fill: parent
                                        look: terminalTile.look
                                        chatting: terminalTile.chatting
                                        always: root.focusMode || root.terminalCount === 1
                                        zoomedSession: terminalTile.zoomed
                                        canvasSessionId: cell.canvasId
                                        wide: Models.DesktopState.canvasWide
                                        chosenWidth: Models.DesktopState.canvasWidth
                                        onHideRequested: Models.DesktopState.closeCanvas()
                                        onWideChosen: chosen => Models.DesktopState.canvasWide = chosen
                                        onWidthChosen: chosen => Models.DesktopState.canvasWidth = chosen
                                        onAsked: terminalTile.forceTerminalFocus()
                                        onInspectSessionRequested: sessionId => root.inspectSessionRequested(sessionId)
                                        onShareSessionRequested: sessionId => root.shareSessionRequested(sessionId)
                                        onCloseRequested: terminalTile.requestClose()
                                        onFindRequested: terminalTile.findInChat()

                                        SessionTile {
                                            id: terminalTile

                                            anchors.fill: parent
                                            sessionId: cell.sessionId
                                            joined: pair.joined
                                            canvasOpen: pair.open
                                            interactionEnabled: root.interactionEnabled && layoutEntry.entryVisible && !pair.zoomed
                                            accessibilitySuppressed:
                                                !layoutEntry.entryVisible
                                            zoomed:
                                                root.focusMode
                                                && cell.sessionId
                                                    === Models.DesktopState
                                                        .selectedSessionId
                                            onInspectSessionRequested: sessionId => root.inspectSessionRequested(sessionId)
                                            onShareSessionRequested: sessionId => root.shareSessionRequested(sessionId)
                                            onDevicesRequested: root.devicesRequested()
                                            onCanvasRequested: section => Models.DesktopState.openCanvas(cell.sessionId, section)
                                        }
                                    }
                                }
                            }

                            Component {
                                id: dividerComponent

                                SessionDivider {
                                    enabled: root.interactionEnabled
                                    dividerId: layoutEntry.stableId
                                    orientation: layoutEntry.orientation
                                    percentage: layoutEntry.percentage
                                    coordinateSpace: stageContent
                                    adjustmentHandler: delta =>
                                        Models.SessionTiling.adjustDivider(
                                            layoutEntry.stableId,
                                            delta)
                                    onDragActiveChanged:
                                        root.dividerDragging = dragActive
                                }
                            }
                        }
                    }
                }

            }

            KScrollBar {
                id: stageScrollBar
                objectName: "stage.scrollbar"
                Accessible.id: objectName
                Accessible.name: qsTr("Session grid scroll bar")
                Accessible.ignored: !visible
                anchors.top: stageViewport.top
                anchors.right: stageViewport.right
                anchors.bottom: stageViewport.bottom
                orientation: Qt.Vertical
                prominent: true
                policy: root.verticalOverflow
                    ? KScrollBar.AlwaysOn
                    : KScrollBar.AlwaysOff
                visible: policy === KScrollBar.AlwaysOn
                size: stageFlick.contentHeight > 0
                    ? Math.min(
                        1,
                        stageFlick.height / stageFlick.contentHeight)
                    : 1
                position: stageFlick.contentHeight > 0
                    ? stageFlick.contentY / stageFlick.contentHeight
                    : 0
                active: visible
                onPositionChanged: {
                    if (pressed)
                        stageFlick.contentY =
                            position * stageFlick.contentHeight
                }
            }

            StageOverview {
                id: overview
                anchors.fill: parent
                visible: !stageFlick.visible
                loading: root.catalogLoading
                failed: root.catalogFailed
                onResumeRequested: root.resumeRequested()
            }
        }
    }
}
