pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Item {
    id: root

    required property bool local
    required property string sessionId
    required property var browser
    required property string computer
    required property bool offline
    property string askTitle: ""
    readonly property string browserState: browser.state || ""
    readonly property string failure: browser.problem || ""
    readonly property string showing: video.showing === "offline" ? "offline"
        : failure.length > 0 ? "failed"
        : browser.getting !== undefined ? "getting"
        : video.showing
    readonly property bool live: showing === "live"
    readonly property bool pictured: live || showing === "resting"
    // A click while the picture was late did nothing. What is typed after it was meant for another field.
    property bool missedClick: false
    readonly property bool canNavigate: browserState === "awake" && !offline && pictured
    readonly property bool blank: !!activeTab && shownAddress.length === 0
    /// The tab has nothing to show yet.
    readonly property bool bare: blank && activeTab.loading !== true
    readonly property bool wakes: visible && browserState === "asleep" && failure.length === 0 && !offline && KodosiTheme.shown
    readonly property var parts: video.window
    readonly property var tabs: (parts.tabs || []).length > 0 ? parts.tabs
        : (browser.tabs || []).map(tab => ({ id: tab.id, title: tab.title, address: tab.url, active: tab.active, loading: false, blocked: 0 }))
    readonly property var activeTab: tabs.find(tab => tab.active) || null
    readonly property string activeTabId: activeTab ? activeTab.id : ""
    property bool openingTab: false
    // An address that someone entered while the browser was still starting.
    property string waitingAddress: ""
    // A question that a press above the page brings up takes the keyboard, so the next key cannot go to a chat.
    property real steeredAt: 0
    property Item typedIn: null
    readonly property string shownAddress: activeTab && activeTab.address !== "about:blank" ? activeTab.address : ""
    readonly property string fileRequest: parts.chooser?.id ?? ""
    property string picking: ""
    /// Where the page shows, below the tabs and the address.
    readonly property Item page: surface
    /// The person writes in it: from the first key until a click, or until the keyboard is elsewhere.
    property bool typing: false

    signal asking(string words)
    signal marking()

    function pickFiles(): void {
        if (!fileRequest || picking === fileRequest || Models.DesktopFiles.busy || !visible)
            return;
        picking = fileRequest;
        if (!Models.DesktopFiles.requestPageFiles(sessionId, fileRequest, parts.chooser.several === true))
            video.step({ kind: "files", chooser: fileRequest, paths: [] });
    }
    onLiveChanged: {
        if (live)
            missedClick = false;
    }
    onCanNavigateChanged: {
        if (!canNavigate) {
            openingTab = false;
            return;
        }
        if (waitingAddress.length > 0)
            video.step({ kind: "open", address: waitingAddress });
        waitingAddress = "";
    }
    onActiveTabIdChanged: {
        // The text belongs to the other tab only.
        if (address?.activeFocus && !(openingTab && blank))
            address.focus = false;
        openingTab = false;
    }
    onFileRequestChanged: {
        picking = "";
        pickFiles();
    }
    onVisibleChanged: {
        if (!visible)
            video.mute();
        pickFiles();
    }
    onOfflineChanged: {
        if (offline)
            video.mute();
    }
    Connections {
        target: Models.DesktopFiles

        function onBusyChanged() {
            if (!Models.DesktopFiles.busy)
                Qt.callLater(root.pickFiles);
        }
        function onPageFilesPicked(sessionId: string, chooser: string, files: list<url>) {
            if (sessionId === root.sessionId && chooser === root.fileRequest && chooser === root.picking)
                Models.Canvas.giveFiles(sessionId, chooser, files);
        }
    }
    onWakesChanged: {
        if (wakes)
            Models.Canvas.wakeAsleep(sessionId);
    }
    Component.onCompleted: {
        if (wakes)
            Models.Canvas.wakeAsleep(sessionId);
        if (Models.Canvas.opensBrowser(sessionId))
            Qt.callLater(nameNewTab);
    }

    Connections {
        target: Models.Canvas

        function onFilesGiven(sessionId: string, chooser: string, keys: list<string>) {
            if (sessionId === root.sessionId && chooser === root.fileRequest)
                video.step({ kind: "files", chooser: chooser, paths: keys });
        }
    }

    function open(): void {
        const typed = address.text.trim();
        if (typed.length === 0)
            return;
        if (canNavigate)
            video.step({ kind: "open", address: typed });
        else
            waitingAddress = typed;
        surface.forceActiveFocus();
    }
    function newTab(): void {
        if (!canNavigate)
            return;
        video.step({ kind: "newTab" });
        nameNewTab();
    }
    function nameNewTab(): void {
        openingTab = true;
        address.text = "";
        address.forceActiveFocus();
    }
    function steer(step: var): void {
        steeredAt = Date.now();
        video.step(step);
    }
    function cursor(shape: string): int {
        switch (shape) {
        case "pointer": return Qt.PointingHandCursor;
        case "text": return Qt.IBeamCursor;
        case "crosshair": return Qt.CrossCursor;
        case "grab": return Qt.OpenHandCursor;
        case "grabbing": return Qt.ClosedHandCursor;
        case "not-allowed": return Qt.ForbiddenCursor;
        case "wait": return Qt.WaitCursor;
        case "col-resize":
        case "ew-resize": return Qt.SizeHorCursor;
        case "row-resize":
        case "ns-resize": return Qt.SizeVerCursor;
        default: return Qt.ArrowCursor;
        }
    }

    // A press with the mouse leaves the keyboard where it is.
    component BarKey: KIconButton {
        size: 26
        enabled: root.canNavigate
        focusPolicy: Qt.TabFocus
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        BrowserTabs {
            Layout.fillWidth: true
            Layout.preferredHeight: 32
            enabled: root.canNavigate
            tabs: root.tabs
            icons: video.icons
            onChosen: id => video.step({ kind: "tab", id: id })
            onClosed: id => root.steer({ kind: "closeTab", id: id })
            onAdded: root.newTab()
        }
        RowLayout {
            Layout.fillWidth: true
            Layout.preferredHeight: 36
            Layout.leftMargin: 6
            Layout.rightMargin: 6
            spacing: 4

            BarKey { glyph: "chevron-left"; Accessible.name: qsTr("Back"); onClicked: root.steer({ kind: "back" }) }
            BarKey { glyph: "chevron-right"; Accessible.name: qsTr("Forward"); onClicked: root.steer({ kind: "forward" }) }
            BarKey { glyph: "refresh"; Accessible.name: qsTr("Reload"); onClicked: root.steer({ kind: "reload" }) }
            KTextField {
                id: address

                readonly property string icon: root.activeTab && !activeFocus ? video.icons[root.activeTab.id] || "" : ""

                Layout.fillWidth: true
                Layout.maximumWidth: 560
                compact: true
                enabled: !root.offline && root.failure.length === 0
                leftPadding: icon.length > 0 ? 30 : 10
                placeholderText: qsTr("Search or enter an address")
                Accessible.name: qsTr("Address")
                text: root.waitingAddress || root.shownAddress
                onTextChanged: {
                    if (!activeFocus)
                        cursorPosition = 0;
                }
                onAccepted: root.open()
                // What the person types stays when the page moves on. The field follows the page again once they leave it.
                onActiveFocusChanged: text = activeFocus ? text : Qt.binding(() => root.waitingAddress || root.shownAddress)

                Image {
                    anchors.left: parent.left
                    anchors.leftMargin: 9
                    anchors.verticalCenter: parent.verticalCenter
                    width: 16
                    height: 16
                    visible: address.icon.length > 0
                    source: address.icon
                    sourceSize: Qt.size(32, 32)
                    smooth: true
                }
            }
            AdblockKey {
                enabled: root.canNavigate
                blocker: root.parts.adblock || null
                address: root.shownAddress
                blockedCount: root.activeTab && root.activeTab.blocked ? Number(root.activeTab.blocked) : 0
                onSwitched: (wanted, site) => video.step({ kind: "adblock", enabled: wanted, site: site })
            }
            BrowserDownloads {
                id: downloads

                local: root.local
                computer: root.computer
                downloads: root.parts.downloads || []
            }
            KIconButton {
                id: sound

                glyph: "speaker"
                size: 26
                active: video.listening
                open: video.waitingForSound && (soundDelay.running || soundHint.running)
                enabled: video.listening || (root.canNavigate && root.parts.selection != null)
                Accessible.name: active ? qsTr("Mute on this device") : qsTr("Turn on sound on this device")
                onClicked: video.toggleSound()
            }
            KIconButton {
                glyph: "key"
                size: 26
                enabled: root.canNavigate
                Accessible.name: qsTr("Sign-in options")
                onClicked: (signInHelp.made() as KDialog).open()

                Later {
                    id: signInHelp
                    sourceComponent: KDialog {
                        title: qsTr("Sign-in options")
                        standardButtons: Dialog.Ok
                        PlainLabel {
                            width: 340
                            wraps: true
                            text: qsTr("Passkeys aren’t available here. On the site, choose another option like a code or approval in its app.")
                                + "\n\n" + (root.browser.ownSignIns === true ? sharedTag.explanation
                                    : qsTr("For private sessions, you can copy sign-ins in Settings › Browser on the computer running this session."))
                        }
                    }
                }
            }
            Tag {
                id: sharedTag

                readonly property string explanation: qsTr("This session is shared, so its browser has its own sign-ins, apart from yours. Everyone in the session uses them.")

                visible: root.browser.ownSignIns === true
                text: qsTr("Shared")
                iconName: "shared.fill"
                Accessible.role: Accessible.StaticText
                Accessible.name: text
                Accessible.description: explanation
                ToolTip.visible: sharedHover.hovered
                ToolTip.text: explanation
                ToolTip.delay: Tip.delay

                HoverHandler { id: sharedHover }
            }
            RowLayout {
                Layout.fillWidth: true
                Layout.minimumWidth: 80
                visible: !!root.browser.last
                spacing: 5

                AgentMark { kind: Models.Agents.kindNamed(root.browser.last ? root.browser.last.agent : ""); size: 14 }
                Caption {
                    Layout.fillWidth: true
                    text: root.browser.last ? root.browser.last.agent + " · " + root.browser.last.words : ""
                    color: KodosiTheme.inkMuted
                    elide: Text.ElideMiddle
                }
            }
        }
        Rectangle {
            id: surface

            Layout.fillWidth: true
            Layout.fillHeight: true
            color: root.pictured ? KodosiTheme.darkLook.terminal : KodosiTheme.sheet
            activeFocusOnTab: true
            Keys.enabled: !prompts.current
            Accessible.role: Accessible.Graphic
            Accessible.name: root.activeTab ? root.activeTab.title || root.activeTab.address : qsTr("Shared browser")

            Behavior on color { ColorAnimation { duration: KodosiTheme.motionFade } }

            onActiveFocusChanged: {
                root.typing = false;
                if (!activeFocus)
                    video.letGo();
            }
            Keys.onPressed: event => {
                if (!root.pictured || root.missedClick)
                    return;
                pointers.dismiss();
                root.typing = true;
                if (event.matches(StandardKey.Paste)) {
                    video.paste();
                    event.accepted = true;
                    return;
                }
                event.accepted = video.key(event.key, event.text, event.modifiers, true);
            }
            Keys.onReleased: event => {
                if (!event.matches(StandardKey.Paste))
                    event.accepted = video.key(event.key, event.text, event.modifiers, false);
            }

            Models.BrowserVideo {
                id: video

                onPasteTooLarge: notice.show(false)
                onDownloadNotice: id => downloads.noticeId = id

                anchors.fill: parent
                pipes: Models.Pipes
                canvas: Models.Canvas
                sessionId: root.sessionId
                offline: root.offline
                active: root.visible && !root.browser.problem && KodosiTheme.shown
                rest: root.live ? 0 : 1
                opacity: root.pictured && !root.bare ? 1 : 0
                visible: opacity > 0

                Behavior on rest { NumberAnimation { duration: KodosiTheme.motionFade } }
                Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade } }
            }
            KIcon {
                anchors.centerIn: parent
                size: 34
                visible: root.pictured && root.bare && root.browserState === "awake"
                name: "browser-a"
                color: KodosiTheme.alpha(KodosiTheme.darkLook.inkFaint, 0.6)
            }
            ClipboardNote {
                id: notice
            }
            VideoCover {
                anchors.fill: parent
                showing: root.showing
                computer: root.computer
                failure: qsTr("Can't show the page")
                problem: root.failure || video.problem
                onRetried: {
                    if (root.failure.length > 0)
                        Models.Canvas.wake(root.sessionId);
                    else
                        video.retry();
                }
            }
            MouseArea {
                anchors.fill: parent
                enabled: root.pictured && !root.live
                acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton

                onPressed: {
                    surface.forceActiveFocus();
                    root.missedClick = true;
                }
            }
            MouseArea {
                anchors.fill: parent
                enabled: root.live && !prompts.current
                acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton
                hoverEnabled: true
                cursorShape: root.cursor(root.parts.shape || "")

                onPressed: mouse => {
                    surface.forceActiveFocus();
                    root.typing = false;
                    pointers.dismiss();
                    video.pointer("press", mouse.x, mouse.y, mouse.button, mouse.modifiers);
                }
                onReleased: mouse => video.pointer("release", mouse.x, mouse.y, mouse.button, mouse.modifiers)
                onCanceled: video.letGo()
                onPositionChanged: mouse => video.pointer("move", mouse.x, mouse.y, mouse.buttons, mouse.modifiers)
                onWheel: wheel => {
                    pointers.dismiss();
                    video.wheel(wheel.x, wheel.y, wheel.pixelDelta, wheel.angleDelta, wheel.phase, wheel.modifiers);
                }
            }
            BrowserPointers {
                id: pointers

                anchors.fill: parent
                browser: root.browser
                feed: video
                address: root.shownAddress
                pictured: root.pictured
            }
            Timer {
                id: soundDelay

                interval: 1000
                running: video.waitingForSound
                onTriggered: soundHint.restart()
            }
            Timer {
                id: soundHint

                interval: 4000
            }
            Capsule {
                anchors.top: parent.top
                anchors.topMargin: 12
                anchors.horizontalCenter: parent.horizontalCenter
                width: Math.max(0, Math.min(implicitWidth, parent.width - 24))
                shown: root.live && video.waitingForSound && !soundDelay.running && soundHint.running
                Accessible.name: hint.text

                Footnote {
                    id: hint

                    horizontalAlignment: Text.AlignHCenter
                    wraps: true
                    text: qsTr("If there’s no sound, pause the video and play it again.")
                    color: KodosiTheme.ink
                }
            }
            Loader {
                anchors.top: parent.top
                anchors.right: parent.right
                anchors.margins: 12
                width: Math.min(332, surface.width - 24)
                active: root.live && downloads.pending
                sourceComponent: downloads.notice
            }
            BrowserMenu {
                feed: video
                askTitle: root.askTitle
                onAsking: words => root.asking(words)
                onMarking: root.marking()
            }
            Repeater {
                id: prompts

                // One delegate owns the question, its answer and the pending button press.
                readonly property string current: root.parts.dialog?.id ?? ""
                onCurrentChanged: {
                    // The card gives the keyboard back.
                    if (itemAt(0)?.activeFocus)
                        (root.typedIn ?? surface).forceActiveFocus();
                    model = current ? [root.parts.dialog] : [];
                }

                delegate: BrowserPrompt {
                    required property var modelData

                    dialog: modelData
                    onAnswered: step => {
                        if (step.id === prompts.current)
                            video.step(step);
                    }
                    Component.onCompleted: {
                        if (!surface.activeFocus && Date.now() - root.steeredAt > 2000)
                            return;
                        root.typedIn = root.Window.activeFocusItem;
                        forceActiveFocus();
                    }
                }
            }
            EmptyState {
                anchors.centerIn: parent
                width: Math.min(320, parent.width - 32)
                visible: root.showing === "getting"
                title: qsTr("Getting the browser, %1%").arg(root.browser.getting ?? 0)
                art: KIcon {
                    size: 28
                    name: "browser-a"
                    color: KodosiTheme.inkMuted
                }
            }
        }
    }
}
