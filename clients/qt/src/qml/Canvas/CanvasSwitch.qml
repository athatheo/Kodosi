pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// What a canvas holds and the way to each section. A kind with nothing yet is fainter. Each kind carries its
/// word while there is room; where there is not, only the chosen one does.
Item {
    id: root

    required property var session
    /// The kind the open canvas shows. Empty beside a closed canvas.
    property string chosen: ""
    /// The kinds carry their words, and the kinds with nothing yet are offered. Off for the short form
    /// beside a closed canvas, which lists only what the canvas holds.
    property bool named: false
    property var pendingCode: null
    readonly property bool codeEnabled: Models.DesktopSettings.showsCode && Models.CanvasWeb.available
        && session.dosi !== true && session.noAccess !== true
    readonly property bool draft: codeEnabled && Models.Canvas.codeDrafts.includes(sessionId)
    readonly property bool inCode: codeEnabled && Models.Canvas.views[sessionId]?.current === "code"
    readonly property var code: codeEnabled ? pendingCode ?? canvas?.code ?? null : null
    readonly property double codeStamp: code?.at ?? 0
    /// The width the switch may take.
    property real room: Infinity
    property Look look: KodosiTheme.lookNamed(session.look)
    readonly property string sessionId: session.id || ""
    readonly property var canvas: session.canvas || null
    readonly property var files: canvas ? canvas.items || [] : []
    /// The keys that are new to the person.
    readonly property var fresh: (Models.Canvas.views[sessionId] || ({})).new || []
    /// The keys that show: the kinds the canvas holds, and in the named form the ones it can open.
    readonly property var shown: {
        const keys = [];
        for (let index = 0; index < kinds.count; ++index) {
            const key = kinds.itemAt(index) as Key;
            if (key && key.listed)
                keys.push(key);
        }
        return keys;
    }
    /// The width with a word on every kind.
    readonly property real wordyWidth: shown.reduce((needed, key) => needed + key.wordyWidth, 4 + (shown.length - 1) * row.spacing)
    readonly property bool wordy: named && wordyWidth <= room
    readonly property var newest: files.reduce((best, item) => !best || item.changed > best.changed ? item : best, null)
    readonly property string change: newest ? newest.key + "\n" + newest.changed : ""
    readonly property string browserChange: canvas && canvas.change && canvas.change.key === "browser" ? String(canvas.change.at) : ""
    property string toldSection: ""
    property string toldWords: ""
    property int flashes: 0
    property bool ready: false

    signal picked(string section)

    function title(section: string): string {
        if (section === "code")
            return qsTr("Code");
        return section === "browser" ? qsTr("Browser") : section === "screen" ? qsTr("Screen") : qsTr("Files");
    }
    function opening(section: string): string {
        return section === "browser" ? qsTr("Open Browser") : section === "screen" ? qsTr("Open Screen") : title(section);
    }
    function icon(section: string): string {
        if (section === "code")
            return "code";
        return section === "browser" ? "browser-a" : section === "screen" ? "display" : "stack";
    }
    function tell(section: string, words: string): void {
        toldSection = section;
        toldWords = words;
        telling.restart();
    }

    function tellCode(): void {
        const name = code?.path?.split("/").pop() || code?.commit?.slice(0, 8);
        tell("code", name || title("code"));
    }

    implicitWidth: row.implicitWidth + 4
    implicitHeight: KodosiTheme.scaled(24) + 4
    visible: shown.length > 0
    Accessible.role: Accessible.PageTabList

    onSessionIdChanged: toldSection = ""
    onChangeChanged: {
        if (ready && newest) {
            tell("files", newest.name);
            ++flashes;
        }
    }
    onCodeStampChanged: {
        if (ready && code)
            tellCode();
    }
    onBrowserChangeChanged: {
        if (ready && browserChange.length > 0)
            tell("browser", title("browser"));
    }
    Component.onCompleted: {
        ready = true;
        if (code && fresh.includes("code"))
            tellCode();
        else if (newest && fresh.includes(newest.key))
            tell("files", newest.name);
    }

    component Key: KKey {
        id: key

        required property string modelData
        readonly property string kind: modelData
        readonly property bool there: kind === "files" ? root.files.length > 0
            : kind === "code" ? root.inCode || root.draft || !!root.code : !!root.canvas && !!root.canvas[kind]
        readonly property bool offered: kind === "files" || kind === "code"
            || (kind === "screen" ? root.session.showsScreen === true : root.session.canControl === true)
        readonly property bool listed: there || root.named && offered
        readonly property bool selected: kind === root.chosen
        readonly property bool news: kind === "code" ? !!root.pendingCode || (!selected && (root.draft || root.fresh.includes("code")))
            : !selected && (kind === "browser" ? root.fresh.includes("browser")
                : kind === "files" && root.files.some(item => root.fresh.includes(item.key)))
        readonly property string told: (!selected || news) && root.toldSection === kind ? root.toldWords : ""
        readonly property string words: told.length > 0 ? told : root.named && (root.wordy || selected) ? root.title(kind) : ""
        readonly property int count: kind === "files" ? root.files.length : 0
        readonly property bool counted: count > 1 && told.length === 0
        readonly property bool doing: kind === "browser" && there && !!root.canvas.browser.doing
        /// The width of the key with its own word, whatever it shows now.
        readonly property real wordyWidth: KodosiTheme.scaled(13) + 5 + own.implicitWidth + (counted ? 5 + number.implicitWidth : 0) + 20

        height: KodosiTheme.scaled(24)
        implicitWidth: Math.max(26, face.implicitWidth + (words.length > 0 ? 20 : 14))
        radius: height / 2
        focusInk: root.look.accentStrong
        visible: listed
        opacity: there || selected ? 1 : 0.5
        tip: (!there || words.length === 0) ? Accessible.name : ""
        Accessible.name: there ? root.title(kind) : root.opening(kind)
        Accessible.description: counted ? number.text : kind === "code" && news ? root.code?.path ?? root.code?.commit ?? "" : ""
        Accessible.role: Accessible.PageTab
        Accessible.selected: selected

        Behavior on implicitWidth { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }

        contentItem: Item {
            Row {
                id: face

                x: key.words.length > 0 ? 9 : 7
                anchors.verticalCenter: parent.verticalCenter
                spacing: 5

                KIcon {
                    anchors.verticalCenter: parent.verticalCenter
                    size: KodosiTheme.scaled(13)
                    name: root.icon(key.kind)
                    solid: key.selected
                    color: key.selected ? root.look.accentStrong : root.look.inkMuted
                }
                Footnote {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: key.words.length > 0
                    width: Math.min(implicitWidth, 160)
                    text: key.words
                    color: key.selected ? root.look.ink : root.look.inkMuted
                    font.weight: Font.Medium
                    elide: Text.ElideMiddle
                }
                Caption {
                    id: number

                    anchors.verticalCenter: parent.verticalCenter
                    visible: key.counted
                    text: String(key.count)
                    color: root.look.inkFaint
                }
            }
            PlainLabel {
                id: own

                visible: false
                text: root.title(key.kind)
                font.pixelSize: KodosiTheme.fontFootnote
                font.weight: Font.Medium
            }
        }
        background: Item {
            Cue {
                anchors.fill: parent
                radius: height / 2
                glints: key.kind === "files" ? root.flashes : 0
            }
            Raised {
                anchors.fill: parent
                radius: height / 2
                look: root.look
                fill: root.look.lifted
                visible: key.selected
            }
            LightRim {
                anchors.fill: parent
                radius: height / 2
                lineWidth: 1.5
                tile: true
                light: root.look.dark ? root.look.accentStrong : root.look.accent
                visible: key.doing
            }
            NewDot {
                x: parent.width - 7
                y: 1
                size: 6
                color: root.look.glowOrange
                visible: key.news
            }
        }
        onClicked: root.picked(kind)
    }

    Timer {
        id: telling

        interval: 4000
        onTriggered: root.toldSection = ""
    }
    Well {
        anchors.fill: parent
        look: root.look
        radius: height / 2
    }
    Row {
        id: row

        x: 2
        y: 2
        spacing: 2

        Repeater {
            id: kinds

            model: root.codeEnabled ? ["files", "browser", "screen", "code"] : ["files", "browser", "screen"]

            Key {}
        }
    }
}
