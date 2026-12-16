pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Item {
    id: root

    required property var launcher
    required property string computer
    required property string computerName
    required property string directory
    readonly property string home: Models.DesktopSettings.homeDirectory
    readonly property var places: launcher.places
    readonly property var listing: remote && !hasRecent && !launcher.listing.path ? places : launcher.listing
    readonly property bool remote: computer.length > 0
    readonly property string currentPath: remote ? listing.path || "" : ""
    readonly property bool browsing: currentPath.length > 0
    readonly property bool hasRecent: (places.recent || []).length > 0
    property string previousChild: ""

    signal picked(string path)
    signal chooseLocal()
    signal closed()

    function normalizeSlash(path: string): string {
        return path ? path.replace(/\\/g, "/").replace(/\/+$/, "") : ""
    }
    function pathKey(path: string): string {
        const clean = normalizeSlash(path)
        return Qt.platform.os === "windows" ? clean.toLowerCase() : clean
    }
    function tilde(path: string): string {
        const cleanPath = normalizeSlash(path)
        const cleanHome = normalizeSlash(home)
        if (!cleanHome)
            return path
        const pathComparable = pathKey(cleanPath)
        const homeComparable = pathKey(cleanHome)
        return pathComparable === homeComparable ? "~"
            : pathComparable.startsWith(homeComparable + "/") ? "~" + cleanPath.slice(cleanHome.length) : path
    }
    function shown(path: string): string {
        if (computer.length === 0)
            return tilde(path)
        const base = places.home || ""
        const separator = base.indexOf("\\") >= 0 ? "\\" : "/"
        const prefix = base.endsWith(separator) ? base : base + separator
        return !path || path === base ? "~" : base.length > 0 && path.startsWith(prefix) ? "~" + separator + path.slice(prefix.length) : path
    }
    function child(name: string): string {
        const separator = (listing.home || "").indexOf("\\") >= 0 ? "\\" : "/"
        return listing.path.endsWith(separator) ? listing.path + name : listing.path + separator + name
    }
    function folderName(path: string): string {
        return path && path === places.home ? qsTr("Home") : shown(path) === "~" ? "~" : Models.Sessions.folderName(path)
    }
    function recentRows(): var {
        if (remote)
            return (places.recent || []).map(path => ({ id: path, icon: "folder", title: folderName(path),
                subtitle: shown(path), current: path === directory }))
        const current = pathKey(directory)
        const seen = new Set([pathKey(home)])
        const rows = []
        const recent = places.recent || Models.Sessions.sessions.filter(session => session.kind === "local")
            .map(session => session.workingDirectory || "")
        for (const path of [directory, Models.DesktopSettings.effectiveWorkingDirectory].concat(recent)) {
            const key = pathKey(path)
            if (path && !seen.has(key)) {
                seen.add(key)
                rows.push({ id: path, icon: "folder", title: folderName(path), subtitle: tilde(path), current: key === current })
            }
        }
        if (home)
            rows.push({ id: home, icon: "folder", title: qsTr("Home"), subtitle: home, current: pathKey(home) === current })
        return rows
    }

    function reset(): void {
        choices.reset()
        previousChild = ""
    }

    function up(): void {
        if (browsing && listing.parent && !launcher.openingFolder) {
            previousChild = Models.Sessions.folderName(listing.path)
            launcher.listFolders(listing.parent, true)
        }
    }

    function confirm(): void {
        if (launcher.openingFolder)
            return
        if (browsing)
            picked(listing.path)
        else if (remote)
            launcher.listFolders(places.home || "", true)
        else
            chooseLocal()
    }

    implicitWidth: 364
    implicitHeight: layout.implicitHeight

    onCurrentPathChanged: {
        if (visible)
            Qt.callLater(reset)
    }

    Shortcut {
        sequence: "Ctrl+Up"
        enabled: choices.activeFocus && root.browsing
        onActivated: root.up()
    }
    Shortcut {
        sequence: "Ctrl+Return"
        enabled: choices.activeFocus && root.browsing
        onActivated: root.confirm()
    }

    ColumnLayout {
        id: layout
        anchors.fill: parent
        spacing: 0

        RowLayout {
            visible: root.remote
            Layout.fillWidth: true
            Layout.leftMargin: 12
            Layout.rightMargin: 14
            Layout.topMargin: 8
            Layout.bottomMargin: 8
            Layout.minimumHeight: KodosiTheme.scaled(26)
            spacing: 7

            KButton {
                visible: root.browsing && root.hasRecent
                text: qsTr("Recent folders")
                variant: KButton.Ghost
                iconName: "chevron-left"
                compact: true
                objectName: "launcher.folder.recents"
                Accessible.id: objectName
                onClicked: root.launcher.closeFolders()
            }
            PlainLabel {
                visible: !root.browsing
                text: qsTr("Recent folders")
                font.weight: Font.DemiBold
                color: KodosiTheme.inkMuted
            }
            Item { Layout.fillWidth: true }
            KIcon {
                name: Models.Devices.computerIcons[root.computer] || "machines"
                color: KodosiTheme.inkMuted
                Layout.preferredWidth: KodosiTheme.scaled(15)
                Layout.preferredHeight: KodosiTheme.scaled(15)
            }
            PlainLabel {
                text: root.computerName
                elide: Text.ElideMiddle
                font.pixelSize: KodosiTheme.fontFootnote
                color: KodosiTheme.inkMuted
            }
        }
        Rectangle { visible: root.remote; Layout.fillWidth: true; implicitHeight: 1; color: KodosiTheme.hairline }
        PlainLabel {
            visible: root.remote && text.length > 0
            Layout.fillWidth: true
            Layout.margins: 12
            text: root.launcher.folderError
            wrapMode: Text.Wrap
            color: KodosiTheme.danger
        }
        RowLayout {
            visible: root.browsing
            Layout.fillWidth: true
            Layout.topMargin: 12
            Layout.leftMargin: 14
            Layout.rightMargin: 14
            spacing: 10

            KIcon {
                name: "folder"
                color: KodosiTheme.inkMuted
                Layout.preferredWidth: KodosiTheme.scaled(23)
                Layout.preferredHeight: KodosiTheme.scaled(23)
            }
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 2

                PlainLabel {
                    Layout.fillWidth: true
                    text: root.folderName(root.listing.path || "")
                    font.pixelSize: KodosiTheme.fontHeadline
                    font.weight: Font.DemiBold
                    elide: Text.ElideMiddle
                }
                PlainLabel {
                    Layout.fillWidth: true
                    text: root.shown(root.listing.path || "")
                    visible: text !== root.folderName(root.listing.path || "")
                    font.family: "monospace"
                    font.pixelSize: KodosiTheme.fontCaption
                    color: KodosiTheme.inkMuted
                    elide: Text.ElideMiddle
                }
            }
            KButton {
                visible: !!root.listing.parent
                enabled: !root.launcher.openingFolder
                Layout.maximumWidth: 134
                compact: true
                iconName: "arrow-up"
                text: root.listing.path === root.listing.home ? root.listing.parent || "" : root.folderName(root.listing.parent || "")
                objectName: "launcher.folder.up"
                Accessible.id: objectName
                Accessible.name: qsTr("Parent folder") + ", " + root.shown(root.listing.parent || "")
                ToolTip.visible: hovered
                ToolTip.text: root.listing.parent || ""
                ToolTip.delay: Tip.delay
                onClicked: root.up()
            }
        }

        Spinner {
            visible: root.remote && !root.places.home && !root.browsing && !root.launcher.folderError
            Layout.alignment: Qt.AlignHCenter
            Layout.margins: 12
            size: 16
        }
        PickerList {
            id: choices

            visible: root.browsing || rows.length > 0
            onVisibleChanged: {
                if (visible)
                    Qt.callLater(root.reset)
            }
            listWidth: root.width
            Layout.fillWidth: true
            subfolders: root.browsing
            initialHighlight: root.previousChild
            rows: root.browsing ? root.listing.folders.map(name => ({ id: name, title: name })) : root.recentRows()
            objectName: root.browsing ? "launcher.list.browse" : "launcher.list.folder"
            Accessible.id: objectName
            onPicked: id => {
                if (root.launcher.openingFolder)
                    return
                if (root.browsing)
                    root.launcher.listFolders(root.child(id), true)
                else
                    root.picked(id)
            }
            onClosed: root.closed()
        }
        Rectangle { Layout.fillWidth: true; implicitHeight: 1; color: KodosiTheme.hairline }
        RowLayout {
            Layout.fillWidth: true
            Layout.margins: 12
            spacing: 8

            Item { Layout.fillWidth: true }
            KButton {
                text: qsTr("Cancel")
                variant: KButton.Ghost
                onClicked: root.closed()
            }
            KButton {
                Layout.maximumWidth: 234
                text: root.browsing ? qsTr("Use %1").arg(root.folderName(root.listing.path)) : qsTr("Choose a folder…")
                iconName: root.browsing ? "check" : ""
                variant: root.browsing ? KButton.Primary : KButton.Secondary
                working: root.launcher.openingFolder
                enabled: !working && (!root.remote || !!root.places.home || !!root.launcher.folderError)
                objectName: root.browsing ? "launcher.folder.use" : "launcher.folder.choose"
                Accessible.id: objectName
                ToolTip.visible: root.browsing && hovered
                ToolTip.text: root.listing.path || ""
                ToolTip.delay: Tip.delay
                onClicked: root.confirm()
            }
        }
    }
}
