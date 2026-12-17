pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import QtQuick.Templates as T
import Kodosi.Models 1.0 as Models

Item {
    id: root

    required property string sessionId
    property bool wide: false
    property bool chatting: false
    property bool projectEmbedded: false
    property bool zoomedSession: false
    required property var session
    readonly property bool dosi: session.dosi === true
    readonly property Look look: dosi ? KodosiTheme.look : KodosiTheme.lookNamed(session.look)
    readonly property var canvas: session.canvas || null
    readonly property var files: canvas ? canvas.items || [] : []
    readonly property string currentKey: Models.Canvas.revision >= 0 && canvas ? Models.Canvas.current(sessionId) : ""
    readonly property string section: currentKey === "browser" || currentKey === "screen" ? currentKey
        : currentKey.length > 0 ? "files" : ""
    readonly property bool shelf: section === "files" && Models.Canvas.revision >= 0 && Models.Canvas.showsShelf(sessionId)
    readonly property var current: currentKey === "browser" && canvas && canvas.browser ? { key: "browser", kind: "browser", browser: canvas.browser }
        : currentKey === "screen" && canvas && canvas.screen ? { key: "screen", kind: "screen" }
        : files.filter(item => item.key === currentKey).map(item => ({ key: item.key, kind: item.kind, title: item.name,
            missing: item.missing === true, item: item }))[0] || null
    readonly property string documentView: current ? liveView(current.item) : ""
    readonly property string loadKey: current && current.item && !current.missing && documentView.length === 0
        ? current.key + "\n" + current.item.revision : ""
    readonly property bool local: session.kind === "local"
    readonly property bool hostOffline: session.kind === "remote" && session.status === "offline"
    readonly property bool screenShared: !!canvas && !!canvas.screen && canvas.screen.shared === true
    readonly property bool agent: Models.DesktopSettings.agentOf(session.program || "") !== "shell"
    readonly property bool asks: session.canControl === true && (dosi || agent)
    readonly property string askTitle: !asks ? ""
        : qsTr("Ask %1 about this").arg(dosi ? "Dosi" : Models.DesktopSettings.agentLabel(session.program))
    property string readyKey: ""
    property string placedKey: ""
    property int readyCount: 0
    property string failure: ""
    property bool revealed: false

    signal widen(bool wide)
    signal hide()
    signal asked()
    signal inspectSessionRequested(string sessionId)
    signal shareSessionRequested(string sessionId)
    signal closeRequested()
    signal findRequested()

    function markSeen(): void {
        if (visible && currentKey.length > 0)
            Models.Canvas.saw(sessionId, currentKey);
    }
    function documentKind(kind: string): bool {
        return kind === "document" || kind === "sheet" || kind === "presentation";
    }
    function kindName(kind: string, view: string): string {
        return view === "text" ? qsTr("Text") : kind === "picture" ? qsTr("Picture") : kind === "pdf" ? qsTr("PDF")
            : kind === "document" ? qsTr("Document") : kind === "sheet" ? qsTr("Sheet")
            : kind === "presentation" ? qsTr("Presentation") : qsTr("Page");
    }
    function glyph(kind: string): string {
        return kind === "document" ? "live-doc" : kind === "picture" || root.documentKind(kind) ? kind : "doc";
    }
    function load(): void {
        failure = "";
        if (!current || !current.item || current.missing || documentView.length > 0)
            return;
        if (readyKey !== current.key)
            readyKey = "";
        if (Models.Canvas.load(sessionId, current.key)) {
            readyKey = current.key;
            ++readyCount;
        }
    }
    function liveView(item: var): string {
        return item && item.missing !== true && Models.CanvasWeb.available
            && Models.DesktopSettings.shownViews[item.view] === true ? item.view : "";
    }
    function placeDocument(): void {
        const key = visible && !shelf && documentView.length > 0 ? currentKey : "";
        if (key === placedKey)
            return;
        if (placedKey.length > 0)
            DocumentViews.hide(sessionId, placedKey, documentPlace);
        placedKey = key;
        if (key.length > 0)
            DocumentViews.show(sessionId, key, documentView, documentPlace);
    }
    function renewView(): void {
        if (body.item && body.key !== currentKey) {
            body.active = false;
            body.active = true;
        }
    }
    function ask(key: string): void {
        const owner = root;
        const send = words => {
            if (owner && owner.visible && owner.currentKey === key)
                owner.askAbout(key, words);
        };
        const page = body.item as CanvasPage;
        if (key === root.placedKey)
            DocumentViews.selection(root.sessionId, key, send);
        else if (page && key === root.currentKey)
            page.selection(send);
        else
            root.askAbout(key, "");
    }
    function askAbout(key: string, words: string): void {
        const question = Models.Canvas.question(root.sessionId, key, words);
        if (root.dosi)
            Models.Dosi.ask(question);
        else if (root.chatting && !!root.session.face)
            Models.Chats.chat(root.sessionId).write(question);
        else if (!Models.SessionActions.input(root.sessionId, question))
            return;
        root.asked();
    }
    function size(bytes: real): string {
        return bytes >= 1048576 ? qsTr("%1 MB").arg((bytes / 1048576).toFixed(1))
            : bytes >= 1024 ? qsTr("%1 KB").arg(Math.round(bytes / 1024)) : qsTr("%1 bytes").arg(bytes);
    }
    function openFileMenu(file: var, source: Item, position: point): void {
        fileMenu.item = file;
        fileMenu.popupFor(source, position);
    }

    objectName: "canvas." + sessionId
    onVisibleChanged: {
        Qt.callLater(placeDocument);
        if (visible)
            Qt.callLater(markSeen);
    }
    onDocumentViewChanged: Qt.callLater(placeDocument)
    onShelfChanged: Qt.callLater(placeDocument)
    Component.onCompleted: {
        placeDocument();
        revealed = true;
    }
    Component.onDestruction: {
        if (placedKey.length > 0)
            DocumentViews.hide(sessionId, placedKey, documentPlace);
    }
    Accessible.id: objectName
    Accessible.role: Accessible.Pane
    Accessible.name: qsTr("Canvas of %1").arg(session.name || qsTr("Session"))

    onLoadKeyChanged: load()
    onCurrentKeyChanged: {
        Qt.callLater(placeDocument);
        Qt.callLater(renewView);
        Qt.callLater(markSeen);
    }

    Connections {
        function onChanged() {
            Qt.callLater(root.markSeen);
        }
        function onLoaded(id: string, key: string) {
            if (id === root.sessionId && root.current && key === root.current.key) {
                root.readyKey = key;
                ++root.readyCount;
            }
        }
        function onFailed(id: string, key: string, message: string) {
            if (id === root.sessionId && root.current && key === root.current.key)
                root.failure = message;
        }
        function onLinkQuestionRequested(id: string, link: url, target: string) {
            if (id === root.sessionId)
                linkReview.ask(link, target);
        }
        function onLinkRefused(id: string, target: string, reason: string) {
            if (id === root.sessionId)
                linkReview.refuse(target, reason);
        }

        target: Models.Canvas
    }
    LinkDialog {
        id: linkReview
        objectName: "canvas.linkReview"
        trust: qsTr("The link comes from a canvas. Open it only if you trust it.")

        onCopyRequested: target => Models.DesktopFiles.copyText(target)
    }
    HoverHandler { id: hover }
    DropArea {
        anchors.fill: parent
        keys: ["text/uri-list"]
        onDropped: drop => {
            Models.AppState.addFiles(root.sessionId, drop.urls);
            drop.accept(Qt.CopyAction);
        }
    }
    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        RowLayout {
            Layout.fillWidth: true
            Layout.preferredHeight: 38
            Layout.leftMargin: root.wide ? 7 : 17
            Layout.rightMargin: 6
            spacing: 6

            Loader {
                active: root.dosi
                visible: active
                sourceComponent: Row {
                    spacing: 8

                    CanvasDock {
                        anchors.verticalCenter: parent.verticalCenter
                        session: root.session
                        chosen: root.section
                        inPanel: true
                        onPressed: section => Models.Canvas.show(root.sessionId, section)
                        onCloseRequested: section => {
                            Models.Canvas.close(root.sessionId, section);
                            if (!Models.Canvas.showsSomething(root.sessionId))
                                root.hide();
                        }
                        onOpenRequested: section => section === "browser" ? Models.Canvas.openBrowser(root.sessionId)
                            : section === "screen" ? Models.Canvas.openScreen(root.sessionId)
                            : Models.Canvas.show(root.sessionId, section)
                        onAddRequested: Models.DesktopFiles.requestFiles(root.sessionId)
                    }
                    KPicker {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: values.length > 1
                        objectName: "dosi.canvas.computer"
                        Accessible.name: qsTr("Computer")
                        values: Models.Sessions.dosiCanvases.map(canvas => ({ value: canvas.computerId, label: canvas.hostLabel }))
                        current: root.session.computerId || ""
                        onPicked: value => Models.DesktopState.dosiCanvasComputer = value
                    }
                }
            }
            Loader {
                active: !root.dosi
                visible: active
                sourceComponent: Row {
                    spacing: 2
                    opacity: root.revealed ? 1 : 0

                    Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }

                    KIconButton {
                        id: panelAdder

                        visible: root.session.canControl === true
                        glyph: "add"
                        size: 26
                        terminalLook: root.look
                        open: panelAddMenu.visible
                        objectName: "canvas.key.open"
                        Accessible.id: objectName
                        Accessible.name: qsTr("Open")
                        onClicked: panelAddMenu.popup(panelAdder, 0, panelAdder.height + 4)

                        KMenu {
                            id: panelAddMenu

                            property var choices: []

                            onAboutToShow: choices = Models.Canvas.closedSections(root.sessionId)
                            Instantiator {
                                model: panelAddMenu.choices
                                onObjectAdded: (index, item) => panelAddMenu.insertItem(index, item)
                                onObjectRemoved: (index, item) => panelAddMenu.removeItem(item)
                                delegate: KMenuItem {
                                    required property string modelData

                                    text: modelData === "browser" ? qsTr("Browser") : modelData === "screen" ? qsTr("Screen") : qsTr("Files")
                                    iconName: modelData === "browser" ? "browser-a" : modelData === "screen" ? "display" : "stack"
                                    objectName: "canvas.key.open." + modelData
                                    onTriggered: modelData === "browser" ? Models.Canvas.openBrowser(root.sessionId)
                                        : modelData === "screen" ? Models.Canvas.openScreen(root.sessionId)
                                        : Models.Canvas.show(root.sessionId, modelData)
                                }
                            }
                            KMenuItem {
                                text: qsTr("Add a file…")
                                iconName: "doc-add"
                                objectName: "canvas.key.add"
                                onTriggered: Models.DesktopFiles.requestFiles(root.sessionId)
                            }
                        }
                    }
                    KIconButton {
                        glyph: root.wide ? "shrink" : "expand"
                        size: 26
                        terminalLook: root.look
                        active: root.wide
                        Accessible.name: root.wide ? qsTr("Side by side") : qsTr("More room")
                        objectName: "canvas.wide"
                        onClicked: root.widen(!root.wide)
                    }
                    KIconButton {
                        visible: !!root.current && root.asks
                        glyph: "message-agent"
                        size: 26
                        terminalLook: root.look
                        Accessible.name: root.askTitle
                        objectName: "canvas.ask"
                        onClicked: root.ask(root.currentKey)
                    }
                }
            }
            Item { Layout.fillWidth: true }
            Loader {
                active: root.dosi
                visible: active
                sourceComponent: Row {
                    spacing: 0
                    opacity: hover.hovered ? 1 : 0.28

                    Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionHover } }

                    KIconButton {
                        visible: !!root.current && root.asks
                        glyph: "message-agent"
                        size: 26
                        terminalLook: root.look
                        Accessible.name: root.askTitle
                        objectName: "canvas.ask"
                        onClicked: root.ask(root.currentKey)
                    }
                    KIconButton {
                        glyph: "canvas"
                        size: 26
                        terminalLook: root.look
                        Accessible.id: objectName
                        Accessible.name: qsTr("Hide canvas")
                        objectName: "canvas.hide"
                        onClicked: root.hide()
                    }
                }
            }
            Loader {
                active: !root.dosi
                visible: active
                sourceComponent: Row {
                    spacing: 6

                    CanvasDock {
                        anchors.verticalCenter: parent.verticalCenter
                        session: root.session
                        chosen: root.section
                        compact: true
                        identifier: "stage.tile." + root.sessionId + ".canvas"
                        visible: !!root.canvas && (root.files.length > 0 || !!root.canvas.browser || !!root.canvas.screen)
                        onPressed: section => Models.Canvas.show(root.sessionId, section)
                    }
                    KIconButton {
                        anchors.verticalCenter: parent.verticalCenter
                        glyph: "canvas"
                        size: 26
                        terminalLook: root.look
                        active: true
                        Accessible.id: objectName
                        Accessible.name: qsTr("Hide canvas")
                        objectName: "canvas.hide"
                        onClicked: root.hide()
                    }
                    Rectangle {
                        anchors.verticalCenter: parent.verticalCenter
                        width: 1
                        height: 14
                        color: KodosiTheme.alpha(root.look.hairline, 0.8)
                    }
                    Row {
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 0

                        KIconButton {
                            id: panelActionsKey

                            glyph: "more"
                            size: 26
                            terminalLook: root.look
                            open: panelActionsMenu.visible
                            objectName: "stage.tile." + root.sessionId + ".actions"
                            Accessible.id: objectName
                            Accessible.name: qsTr("Actions")
                            onClicked: panelActionsMenu.popup(panelActionsKey, panelActionsKey.width - panelActionsMenu.width, panelActionsKey.height + 4)

                            SessionActionsMenu {
                                id: panelActionsMenu

                                chatting: root.chatting
                                session: root.session
                                sessionId: root.sessionId
                                identifier: "stage.tile." + root.sessionId
                                projectEmbedded: root.projectEmbedded
                                zoomed: root.zoomedSession
                                onCanvasRequested: section => Models.Canvas.show(root.sessionId, section)
                                onShareRequested: root.shareSessionRequested(root.sessionId)
                                onInspectRequested: root.inspectSessionRequested(root.sessionId)
                                onFindRequested: root.findRequested()
                            }
                        }
                        KIconButton {
                            glyph: "close"
                            size: 26
                            terminalLook: root.look
                            destructive: true
                            objectName: "stage.tile." + root.sessionId + ".close"
                            Accessible.id: objectName
                            Accessible.name: qsTr("Close session")
                            onClicked: root.closeRequested()
                        }
                    }
                }
            }
        }
        Rectangle {
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.topMargin: 3
            Layout.leftMargin: 5
            Layout.rightMargin: 5
            Layout.bottomMargin: 5
            radius: KodosiTheme.radiusSm
            color: KodosiTheme.sheet
            clip: true
            opacity: root.dosi || root.revealed ? 1 : 0

            Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }

            ColumnLayout {
                anchors.fill: parent
                spacing: 0

                RowLayout {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 32
                    Layout.leftMargin: 6
                    Layout.rightMargin: 6
                    visible: root.section === "files"
                    spacing: 4

                    AbstractButton {
                        id: all

                        Layout.preferredHeight: 24
                        implicitWidth: allRow.implicitWidth + 18
                        hoverEnabled: true
                        objectName: "canvas.files.all"
                        Accessible.id: objectName
                        Accessible.name: qsTr("All files")
                        Accessible.selected: root.shelf
                        ToolTip.text: Accessible.name
                        ToolTip.visible: hovered
                        ToolTip.delay: Tip.delay
                        contentItem: Item {
                            Row {
                                id: allRow

                                x: 9
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 5

                                KIcon {
                                    anchors.verticalCenter: parent.verticalCenter
                                    width: KodosiTheme.scaled(12)
                                    height: KodosiTheme.scaled(12)
                                    name: "stack"
                                    color: root.shelf ? KodosiTheme.ink : KodosiTheme.inkMuted
                                }
                                PlainLabel {
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: String(root.files.length)
                                    color: root.shelf ? KodosiTheme.ink : KodosiTheme.inkMuted
                                    font.pixelSize: KodosiTheme.fontFootnote
                                    font.weight: Font.Medium
                                }
                            }
                        }
                        background: Raised { radius: height / 2; visible: root.shelf }
                        onClicked: Models.Canvas.showShelf(root.sessionId, !root.shelf)
                    }
                    Flickable {
                        id: tabsArea

                        Layout.fillWidth: true
                        Layout.preferredHeight: 26
                        contentWidth: tabs.implicitWidth
                        clip: true
                        boundsBehavior: Flickable.StopAtBounds

                        WheelHandler {
                            onWheel: event => {
                                const step = event.pixelDelta.x || event.pixelDelta.y || (event.angleDelta.x || event.angleDelta.y) / 2;
                                tabsArea.contentX = Math.max(0, Math.min(tabsArea.contentWidth - tabsArea.width, tabsArea.contentX - step));
                            }
                        }
                        Row {
                            id: tabs

                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 2

                            Repeater {
                                model: root.files

                                AbstractButton {
                                    id: tab

                                    required property var modelData
                                    readonly property bool selected: !root.shelf && modelData.key === root.currentKey
                                    readonly property bool fresh: !selected && Models.Canvas.revision >= 0
                                        && Models.Canvas.isNew(root.sessionId, modelData.key)
                                    readonly property bool closing: hovered

                                    function keepInView(): void {
                                        if (selected || activeFocus)
                                            Qt.callLater(() => {
                                                tabs.forceLayout();
                                                tabsArea.positionViewAtChild(tab, Flickable.Contain);
                                            });
                                    }

                                    height: 24
                                    implicitWidth: Math.min(200, tabRow.implicitWidth + 17)
                                    hoverEnabled: true
                                    objectName: "canvas.file." + modelData.key
                                    Accessible.id: objectName
                                    Accessible.name: modelData.name
                                    Accessible.role: Accessible.PageTab
                                    Accessible.selected: selected
                                    ToolTip.text: modelData.missing === true ? qsTr("%1 is missing").arg(modelData.key) : modelData.key
                                    ToolTip.visible: hovered
                                    ToolTip.delay: Tip.delay

                                    contentItem: Item {
                                        RowLayout {
                                            id: tabRow

                                            x: 7
                                            width: Math.min(implicitWidth, tab.width - 17)
                                            anchors.verticalCenter: parent.verticalCenter
                                            spacing: 5

                                            KIcon {
                                                Layout.preferredWidth: KodosiTheme.scaled(12)
                                                Layout.preferredHeight: KodosiTheme.scaled(12)
                                                opacity: tab.closing ? 0 : 1
                                                name: root.glyph(tab.modelData.kind)
                                                solid: tab.selected
                                                color: tab.selected ? KodosiTheme.accentStrong : KodosiTheme.inkFaint
                                            }
                                            PlainLabel {
                                                Layout.fillWidth: true
                                                text: tab.modelData.name
                                                color: tab.modelData.missing === true ? KodosiTheme.inkFaint
                                                    : tab.selected || tab.hovered ? KodosiTheme.ink : KodosiTheme.inkMuted
                                                font.pixelSize: KodosiTheme.fontFootnote
                                                font.weight: Font.Medium
                                                elide: Text.ElideMiddle
                                            }
                                        }
                                    }
                                    background: Item {
                                        Raised { anchors.fill: parent; radius: height / 2; visible: tab.selected }
                                        Rectangle {
                                            anchors.fill: parent
                                            radius: height / 2
                                            color: "transparent"
                                            border.width: tab.visualFocus ? 1.5 : 0
                                            border.color: KodosiTheme.accentStrong
                                        }
                                        BreathingDot { x: parent.width - 8; y: 2; size: 6; color: KodosiTheme.glowOrange; visible: tab.fresh }
                                    }
                                    onClicked: Models.Canvas.pick(root.sessionId, modelData.key)
                                    T.ContextMenu.onRequested: position => root.openFileMenu(tab.modelData, tab, position)
                                    onSelectedChanged: keepInView()
                                    onActiveFocusChanged: keepInView()
                                    Component.onCompleted: keepInView()

                                    RemoveKey {
                                        x: 5
                                        z: 2
                                        anchors.verticalCenter: parent.verticalCenter
                                        size: 16
                                        visible: tab.closing
                                        objectName: "canvas.remove." + tab.modelData.key
                                        onClicked: Models.Canvas.remove(root.sessionId, tab.modelData.key)
                                    }
                                }
                            }
                        }
                    }
                }
                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 1
                    visible: root.section === "files"
                    color: KodosiTheme.alpha(KodosiTheme.hairline, 0.6)
                }
                Item {
                    Layout.fillWidth: true
                    Layout.fillHeight: true

                    KScrollView {
                        id: shelfView

                        anchors.fill: parent
                        visible: root.shelf
                        contentWidth: availableWidth
                        objectName: "canvas.shelf"
                        Accessible.id: objectName

                        Flow {
                            x: 16
                            y: 18
                            width: shelfView.availableWidth - 32
                            spacing: 14

                            Repeater {
                                model: root.files.slice().reverse()

                                AbstractButton {
                                    id: card

                                    required property var modelData
                                    readonly property bool fresh: Models.Canvas.revision >= 0 && Models.Canvas.isNew(root.sessionId, modelData.key)

                                    width: 104
                                    height: 122
                                    hoverEnabled: true
                                    objectName: "canvas.card." + modelData.key
                                    Accessible.id: objectName
                                    Accessible.name: modelData.name
                                    contentItem: Column {
                                        spacing: 8

                                        Item {
                                            id: sheet

                                            width: card.width
                                            height: 76
                                            transform: [
                                                Rotation {
                                                    origin.x: sheet.width / 2
                                                    origin.y: sheet.height
                                                    angle: card.hovered ? -1.2 : 0

                                                    Behavior on angle { NumberAnimation { duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot } }
                                                },
                                                Translate {
                                                    y: card.hovered ? -2 : 0

                                                    Behavior on y { NumberAnimation { duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot } }
                                                }
                                            ]

                                            Raised {
                                                anchors.fill: parent
                                                radius: KodosiTheme.radiusMd
                                                fill: KodosiTheme.lifted
                                                elevation: card.hovered ? 2 : 1
                                                visible: card.modelData.missing !== true
                                            }
                                            DashedSlot {
                                                anchors.fill: parent
                                                radius: KodosiTheme.radiusMd
                                                visible: card.modelData.missing === true
                                            }
                                            IconTile {
                                                anchors.centerIn: parent
                                                iconName: root.glyph(card.modelData.kind)
                                                tint: card.modelData.missing === true ? KodosiTheme.inkFaint : KodosiTheme.tileAmber
                                                size: 28
                                            }
                                            BreathingDot { x: parent.width - 4; y: -3; size: 7; color: KodosiTheme.glowOrange; visible: card.fresh }
                                        }
                                        PlainLabel {
                                            width: card.width
                                            text: card.modelData.name
                                            color: card.modelData.missing === true ? KodosiTheme.inkFaint : KodosiTheme.ink
                                            font.pixelSize: KodosiTheme.fontFootnote
                                            font.weight: Font.Medium
                                            horizontalAlignment: Text.AlignHCenter
                                            elide: Text.ElideMiddle
                                        }
                                        PlainLabel {
                                            width: card.width
                                            text: card.modelData.missing === true ? qsTr("Missing")
                                                : root.kindName(card.modelData.kind, card.modelData.view) + " · " + root.size(card.modelData.bytes || 0)
                                            color: KodosiTheme.inkFaint
                                            font.pixelSize: KodosiTheme.fontCaption
                                            horizontalAlignment: Text.AlignHCenter
                                            elide: Text.ElideRight
                                        }
                                    }
                                    background: Item {}
                                    onClicked: Models.Canvas.pick(root.sessionId, modelData.key)
                                    T.ContextMenu.onRequested: position => root.openFileMenu(card.modelData, card, position)

                                    RemoveKey {
                                        x: -6
                                        y: -6
                                        z: 2
                                        size: 18
                                        visible: card.hovered
                                        backed: true
                                        objectName: "canvas.card.remove." + card.modelData.key
                                        onClicked: Models.Canvas.remove(root.sessionId, card.modelData.key)
                                    }
                                }
                            }
                        }
                    }
                    Item {
                        id: documentPlace

                        anchors.fill: parent
                        visible: root.placedKey.length > 0
                    }
                    Loader {
                        id: body

                        property string key: ""

                        anchors.fill: parent
                        visible: !root.shelf
                        sourceComponent: !root.current || root.documentView.length > 0 ? null
                            : root.current.kind === "browser" ? browserView
                            : root.current.kind === "screen" ? (root.local ? hereScreenView : screenView)
                            : root.current.missing ? missingView
                            : root.readyKey !== root.current.key ? (root.failure.length > 0 ? failureView : loadingView)
                            : root.current.kind === "picture" ? pictureView
                            : root.documentKind(root.current.kind) || !Models.CanvasWeb.available ? fileView
                            : pageView
                        onLoaded: key = root.currentKey
                    }
                    Spinner {
                        id: opening

                        anchors.centerIn: parent
                        size: 18
                        visible: !root.current && Models.Canvas.revision >= 0 && Models.Canvas.opens(root.sessionId)
                    }
                    Column {
                        anchors.centerIn: parent
                        spacing: 10
                        visible: root.dosi && !root.current && !opening.visible

                        DosiFace {
                            anchors.horizontalCenter: parent.horizontalCenter
                            size: 44
                            mood: root.session.canControl === true ? "resting" : "off"
                            still: true
                        }
                        PlainLabel {
                            anchors.horizontalCenter: parent.horizontalCenter
                            text: root.session.canControl === true ? qsTr("The canvas shows nothing.")
                                : root.hostOffline ? qsTr("%1 is offline").arg(root.session.hostLabel || "") : qsTr("Connecting")
                            color: KodosiTheme.inkMuted
                        }
                    }
                    Column {
                        anchors.centerIn: parent
                        width: Math.min(parent.width - 32, 360)
                        spacing: 14
                        visible: !root.dosi && !root.current && !opening.visible

                        KIcon {
                            anchors.horizontalCenter: parent.horizontalCenter
                            width: 30
                            height: 30
                            name: "canvas"
                            color: KodosiTheme.inkFaint
                        }
                        PlainLabel {
                            anchors.horizontalCenter: parent.horizontalCenter
                            text: qsTr("The canvas shows nothing.")
                            color: KodosiTheme.inkMuted
                        }
                        Flow {
                            anchors.horizontalCenter: parent.horizontalCenter
                            width: parent.width
                            visible: root.session.canControl === true
                            spacing: 8

                            KButton {
                                compact: true
                                iconName: "doc-add"
                                text: qsTr("Add a file…")
                                onClicked: Models.DesktopFiles.requestFiles(root.sessionId)
                            }
                            KButton {
                                compact: true
                                iconName: "browser-a"
                                text: qsTr("Open Browser")
                                onClicked: Models.Canvas.openBrowser(root.sessionId)
                            }
                            KButton {
                                visible: root.session.showsScreen === true
                                compact: true
                                iconName: "display"
                                text: qsTr("Open Screen")
                                onClicked: Models.Canvas.openScreen(root.sessionId)
                            }
                        }
                    }
                }
            }
        }
    }
    KMenu {
        id: fileMenu

        property var item: null

        KMenuItem {
            text: qsTr("Save a copy")
            iconName: "save"
            visible: !!fileMenu.item && fileMenu.item.missing !== true
            onTriggered: Models.Canvas.saveCopy(root.sessionId, fileMenu.item.key)
        }
        KMenuItem {
            text: qsTr("Show in folder")
            iconName: "folder"
            visible: root.local && !!fileMenu.item && fileMenu.item.missing !== true
            onTriggered: Models.DesktopFiles.showInFolder(fileMenu.item.recoveredPath || fileMenu.item.key)
        }
        KMenuItem {
            text: root.askTitle
            iconName: "message-agent"
            visible: root.asks
            onTriggered: root.ask(fileMenu.item.key)
        }
        KMenuItem {
            text: qsTr("Remove from canvas")
            iconName: "close"
            onTriggered: Models.Canvas.remove(root.sessionId, fileMenu.item.key)
        }
        KMenuItem {
            text: qsTr("Remove all from canvas")
            iconName: "close"
            visible: root.files.length > 1
            onTriggered: Models.Canvas.removeAll(root.sessionId)
        }
        MenuSeparator {
            visible: trashItem.visible
            contentItem: Rectangle { implicitHeight: 1; color: KodosiTheme.hairline }
        }
        KMenuItem {
            id: trashItem

            text: qsTr("Move to trash")
            iconName: "trash"
            destructive: true
            visible: !!fileMenu.item && fileMenu.item.missing !== true
            onTriggered: Models.Canvas.trash(root.sessionId, fileMenu.item.key)
        }
    }
    Component {
        id: browserView

        CanvasBrowser {
            sessionId: root.sessionId
            browser: root.current.browser
            computer: root.session.hostLabel || ""
            offline: root.hostOffline
            askTitle: root.askTitle
            onAsking: words => root.askAbout("browser", words)
        }
    }
    Component {
        id: screenView

        CanvasScreen {
            sessionId: root.sessionId
            computer: root.session.hostLabel || ""
            shared: root.screenShared
            offline: root.hostOffline
        }
    }
    Component {
        id: hereScreenView

        Item {
            EmptyState {
                anchors.centerIn: parent
                width: Math.min(340, parent.width - 32)
                title: qsTr("This computer's screen")
                message: root.screenShared ? qsTr("Your other devices show it on this canvas.") : qsTr("Sharing is off")
                objectName: "canvas.screen.here"
                art: IconWell { iconName: "display" }

                KButton {
                    visible: !root.screenShared
                    text: qsTr("Turn on")
                    objectName: "canvas.screen.here.share"
                    Accessible.id: objectName
                    onClicked: Models.Canvas.shareScreen(true)
                }
            }
        }
    }
    Component {
        id: pageView

        CanvasPage {
            sessionId: root.sessionId
            address: root.readyCount >= 0 && root.current ? Models.Canvas.pageAddress(root.sessionId, root.current.key) : ""
        }
    }
    Component {
        id: pictureView

        Item {
            Image {
                anchors.centerIn: parent
                width: Math.min(implicitWidth, parent.width)
                height: Math.min(implicitHeight, parent.height)
                source: root.readyCount >= 0 && root.current ? Models.Canvas.pictureAddress(root.sessionId, root.current.key) : ""
                sourceSize: Qt.size(Math.round(Screen.width * Screen.devicePixelRatio), Math.round(Screen.height * Screen.devicePixelRatio))
                fillMode: Image.PreserveAspectFit
                cache: false
                smooth: true
                Accessible.role: Accessible.Graphic
                Accessible.name: root.current ? root.current.title : ""
            }
        }
    }
    Component {
        id: fileView

        CanvasFile {
            sessionId: root.sessionId
            item: root.current.item
            local: root.local
        }
    }
    Component {
        id: missingView

        Item {
            EmptyState {
                anchors.centerIn: parent
                width: Math.min(340, parent.width - 32)
                title: qsTr("The file is missing")
                message: root.current ? root.current.key : ""
            }
        }
    }
    Component {
        id: failureView

        Item {
            EmptyState {
                anchors.centerIn: parent
                width: Math.min(340, parent.width - 32)
                title: qsTr("This did not load")
                message: root.failure

                KButton { text: qsTr("Try again"); onClicked: root.load() }
            }
        }
    }
    Component {
        id: loadingView

        Item {
            Spinner { anchors.centerIn: parent; size: 18 }
        }
    }
}
