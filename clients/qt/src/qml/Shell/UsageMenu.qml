pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

KMenu {
    id: root

    readonly property var sections: Models.Launcher.usageSections
    readonly property real dial: 26
    readonly property real column: 44
    property double now: Date.now()

    signal startRequested(string agent, string account)

    title: qsTr("Usage")
    width: 308
    available: Models.Launcher.usageAvailable
    onAboutToShow: now = Date.now()
    Timer {
        running: root.visible
        interval: 60000
        repeat: true
        onTriggered: {
            root.now = Date.now()
            Models.Launcher.refreshUsage()
        }
    }
    mark: Component {
        UsageRing {
            width: 14
            height: 14
            limit: Models.Launcher.usageNearest ?? null
            loading: Models.Launcher.loadingUsage
            lineWidth: 1.75
        }
    }

    Column {
        width: root.availableWidth
        objectName: "sidebar.usage.panel"
        Accessible.role: Accessible.Grouping
        Accessible.name: qsTr("Usage")

        PlainLabel {
            visible: root.sections.length === 0
            leftPadding: 8
            height: 30
            verticalAlignment: Text.AlignVCenter
            text: qsTr("No plan limits to show")
            color: KodosiTheme.inkFaint
            font.pixelSize: KodosiTheme.fontFootnote
        }
        Repeater {
            model: root.sections

            delegate: Column {
                id: section

                required property var modelData
                required property int index
                readonly property var windows: modelData.windows
                readonly property bool grouped: windows.length > 0 && windows.every(entry => entry.scope && entry.minutes)
                readonly property var scopes: grouped
                    ? windows.map(entry => entry.scope).filter((name, i, names) => names.indexOf(name) === i).sort() : []
                readonly property var columns: grouped
                    ? windows.filter((entry, index) => windows.findIndex(other => other.minutes === entry.minutes) === index)
                    : windows

                width: parent.width

                Rectangle {
                    visible: section.index > 0
                    x: 8
                    width: parent.width - 16
                    height: 9
                    color: "transparent"

                    Rectangle {
                        anchors.verticalCenter: parent.verticalCenter
                        width: parent.width
                        height: 1
                        color: KodosiTheme.hairline
                    }
                }
                Item {
                    width: parent.width
                    height: !section.grouped && section.windows.some(entry => entry.scope && entry.minutes) ? 36 : 24

                    Row {
                        x: 8
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 8

                        AgentMark {
                            anchors.verticalCenter: parent.verticalCenter
                            program: section.modelData.agent
                            size: 15
                        }
                        PlainLabel {
                            anchors.verticalCenter: parent.verticalCenter
                            text: Models.DesktopSettings.agentLabel(section.modelData.agent)
                            color: KodosiTheme.inkMuted
                            font.pixelSize: KodosiTheme.fontCaption
                            font.weight: Font.Medium
                        }
                    }
                    Row {
                        anchors.right: parent.right
                        anchors.rightMargin: 8
                        anchors.verticalCenter: parent.verticalCenter

                        Repeater {
                            model: section.grouped ? [] : section.windows

                            delegate: PlainLabel {
                                required property var modelData

                                width: root.column
                                horizontalAlignment: Text.AlignHCenter
                                text: modelData.scope && modelData.minutes ? modelData.scope + "\n" + modelData.period : modelData.window
                                maximumLineCount: 2
                                Accessible.name: modelData.window
                                color: KodosiTheme.inkFaint
                                font.pixelSize: KodosiTheme.fontCaption
                                fontSizeMode: Text.HorizontalFit
                                minimumPixelSize: Math.round(KodosiTheme.fontCaption * 0.8)
                                elide: Text.ElideRight
                            }
                        }
                    }
                }
                Repeater {
                    model: section.modelData.rows

                    delegate: AbstractButton {
                        id: account

                        required property var modelData
                        readonly property var usage: modelData.usage ?? null
                        readonly property bool stale: !!usage && root.now - usage.readAtMs > 60000

                        width: section.width
                        height: section.grouped ? groups.implicitHeight + 36 : section.windows.length > 0 ? 50 : 38
                        hoverEnabled: true
                        activeFocusOnTab: true
                        objectName: "sidebar.usage." + section.modelData.agent + "." + modelData.name
                        Accessible.role: Accessible.Button
                        Accessible.name: [modelData.title, Models.DesktopSettings.agentLabel(section.modelData.agent)]
                            .concat(usage ? usage.limits.map(limit => Models.Launcher.spokenWithReset(limit, root.now)) : []).join(", ")
                        Accessible.description: qsTr("Opens the launcher with this account")
                        ToolTip.visible: hovered
                        ToolTip.text: modelData.identity || modelData.title
                        ToolTip.delay: Tip.delay
                        onClicked: root.startRequested(section.modelData.agent, modelData.name)
                        Keys.onReturnPressed: clicked()
                        Keys.onEnterPressed: clicked()

                        background: Rectangle {
                            radius: KodosiTheme.radiusSm
                            color: account.hovered || account.visualFocus ? KodosiTheme.mix(KodosiTheme.lifted, KodosiTheme.ink, 0.06) : "transparent"

                            Behavior on color { ColorAnimation { duration: KodosiTheme.motionHover } }
                        }
                        contentItem: Item {
                            opacity: account.stale ? 0.55 : 1

                            Row {
                                x: 8
                                y: section.grouped ? 6 : (parent.height - height) / 2
                                spacing: 9

                                AccountMark {
                                    anchors.verticalCenter: parent.verticalCenter
                                    initial: account.modelData.title.charAt(0)
                                    key: account.modelData.key
                                    signedIn: true
                                    tint: Identity.accountTint(section.modelData.agent, account.modelData.place)
                                    size: 20
                                }
                                PlainLabel {
                                    anchors.verticalCenter: parent.verticalCenter
                                    width: account.width - 16 - 29 - Math.max(1, section.columns.length) * root.column - 10
                                    text: account.modelData.title
                                    color: KodosiTheme.ink
                                    font.weight: Font.Medium
                                    elide: Text.ElideMiddle
                                }
                            }
                            Row {
                                anchors.right: parent.right
                                anchors.rightMargin: 8
                                y: section.grouped ? 6 : (parent.height - height) / 2

                                Repeater {
                                    model: section.grouped ? section.columns : []

                                    delegate: PlainLabel {
                                        required property var modelData
                                        width: root.column
                                        height: 20
                                        horizontalAlignment: Text.AlignHCenter
                                        verticalAlignment: Text.AlignVCenter
                                        text: modelData.period
                                        color: KodosiTheme.inkFaint
                                        font.pixelSize: KodosiTheme.fontCaption
                                    }
                                }
                            }
                            Column {
                                id: groups
                                x: 8
                                y: section.grouped ? 30 : (parent.height - height) / 2
                                width: parent.width - 16
                                spacing: 4

                                Repeater {
                                    model: section.grouped ? section.scopes : [""]

                                    delegate: Item {
                                        id: group
                                        required property var modelData
                                        width: groups.width
                                        height: Math.max(label.implicitHeight, gauges.height)

                                        PlainLabel {
                                            id: label
                                            anchors.verticalCenter: parent.verticalCenter
                                            width: parent.width - gauges.width - 8
                                            color: KodosiTheme.inkMuted
                                            font.pixelSize: KodosiTheme.fontFootnote
                                            text: group.modelData
                                            wrapMode: Text.Wrap
                                        }
                                        Row {
                                            id: gauges
                                            anchors.right: parent.right
                                            anchors.verticalCenter: parent.verticalCenter

                                            Repeater {
                                                model: section.columns.length ? section.columns : [null]
                                                delegate: Gauge {
                                                    required property var modelData
                                                    usage: account.usage
                                                    loading: !account.usage && !!account.modelData.identity && Models.Launcher.loadingUsage
                                                    period: modelData
                                                    scope: group.modelData
                                                }
                                            }
                                        }
                                    }
                                }
                            }

                        }
                        KFocusIndicator { active: account.visualFocus }
                    }
                }
            }
        }
    }

    component Gauge: Item {
        id: slot

        required property var usage
        required property var period
        required property string scope
        required property bool loading
        readonly property var limit: usage && period
            ? usage.limits.find(entry => scope ? entry.scope === scope && entry.minutes === period.minutes : entry.id === period.id) ?? null : null
        readonly property string reset: limit ? Models.Launcher.resetIn(limit, root.now) : ""

        width: root.column
        height: period ? root.dial + 16 : root.dial

        UsageDial {
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.top: parent.top
            visible: slot.limit !== null || !slot.usage
            limit: slot.limit
            loading: slot.loading
            size: root.dial
        }
        PlainLabel {
            anchors.bottom: parent.bottom
            width: parent.width
            visible: slot.reset.length > 0
            horizontalAlignment: Text.AlignHCenter
            text: slot.reset
            color: KodosiTheme.inkFaint
            font.pixelSize: KodosiTheme.fontCaption2
            font.weight: Font.Medium
            font.features: { "tnum": 1 }
            fontSizeMode: Text.HorizontalFit
            minimumPixelSize: Math.round(KodosiTheme.fontCaption2 * 0.75)
            elide: Text.ElideRight
        }
    }
}
