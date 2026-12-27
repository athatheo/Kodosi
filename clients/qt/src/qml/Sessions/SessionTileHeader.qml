pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// The first line of a tile: what the session is, how it stands and what someone can do with it.
Rectangle {
    id: root

    required property var session
    required property string sessionId
    required property string sessionName
    required property Look look
    required property var power
    required property bool away
    required property bool unreachable
    property bool active: false
    property bool joined: false
    property bool projectEmbedded: false
    property bool canvasOpen: false
    property bool chatting: false
    property bool zoomed: false
    property bool pointed: false
    property bool renaming: false
    /// What the session could not do last.
    property string problem: ""
    /// A narrow header leaves out what the session shows elsewhere, and shortens its name. The keys stay in sight.
    readonly property bool compact: width < KodosiTheme.scaled(520)
    readonly property var viewers: Identity.viewers(session)
    readonly property bool lostComputer: session.connected === true && away && !unreachable

    signal selected()
    signal facePicked(string face)
    signal keysReturned()

    topLeftRadius: KodosiTheme.radiusTile
    topRightRadius: KodosiTheme.radiusTile
    color: root.joined ? "transparent" : root.active ? root.look.bandSelected : root.look.band

    TapHandler { onTapped: root.selected() }
    SessionDragSource {
        anchors.fill: parent
        enabled: !root.projectEmbedded
        sessionId: root.sessionId
    }
    RowLayout {
        id: headerRow

        anchors.fill: parent
        anchors.leftMargin: root.projectEmbedded ? 11 : 9
        anchors.rightMargin: root.canvasOpen ? 20 : 6
        spacing: root.compact ? 6 : 8

        AgentMark {
            visible: !root.projectEmbedded
            program: root.session.program || ""
            size: 20
            session: root.session
        }
        KKey {
            id: nameButton

            Layout.fillWidth: root.compact
            Layout.minimumWidth: root.compact ? Math.min(implicitWidth, KodosiTheme.scaled(36)) : -1
            Layout.maximumWidth: Math.min(Math.ceil(implicitWidth), Math.max(80, root.width * 0.4))
            Layout.leftMargin: -6
            Layout.rightMargin: -6
            implicitHeight: KodosiTheme.scaled(24)
            focusInk: root.look.accentStrong
            visible: !root.projectEmbedded && !root.renaming
            enabled: root.session.isOwner === true
            tip: enabled ? qsTr("Rename") : ""
            leftPadding: 6
            rightPadding: 6
            Accessible.name: root.sessionName
            Accessible.description: enabled ? qsTr("Renames the session") : ""
            onClicked: {
                root.selected();
                root.renaming = true;
            }

            fill: nameButton.hovered && nameButton.enabled ? KodosiTheme.mix(root.look.lifted, root.look.ink, 0.1) : "transparent"
            contentItem: PlainLabel {
                text: root.sessionName
                color: root.look.ink
                font.weight: Font.DemiBold
                verticalAlignment: Text.AlignVCenter
            }
        }
        Loader {
            Layout.preferredWidth: Math.min(240, Math.max(140, root.width * 0.35))
            Layout.preferredHeight: KodosiTheme.scaled(24)
            active: root.renaming
            visible: active
            sourceComponent: RenameField {
                compact: true
                name: root.session.name || ""
                look: root.look
                Accessible.name: qsTr("Session name")
                onNamed: name => Models.SessionActions.rename(root.sessionId, name)
                onEnded: {
                    const hadKeys = activeFocus;
                    root.renaming = false;
                    if (hadKeys)
                        root.keysReturned();
                }

                background: Rectangle {
                    radius: KodosiTheme.radiusXs
                    color: root.look.well
                    border.width: 1
                    border.color: KodosiTheme.alpha(root.look.accent, 0.75)
                }
            }
        }
        Loader {
            active: !root.projectEmbedded && root.session.canSwitchFace === true
            visible: active
            sourceComponent: faceSwitchComponent
        }
        Loader {
            Layout.maximumWidth: Math.max(80, root.width * 0.45)
            active: root.projectEmbedded || !root.compact && (root.session.kind === "remote" || !!root.session.placeName)
            visible: active
            sourceComponent: TilePlace {
                session: root.session
                projectEmbedded: root.projectEmbedded
                look: root.look
            }
        }
        Loader {
            active: root.projectEmbedded && root.session.canSwitchFace === true
            visible: active
            sourceComponent: faceSwitchComponent
        }
        Loader {
            active: !root.compact && (root.session.added ?? -1) >= 0
            visible: active
            sourceComponent: KButton {
                compact: true
                variant: KButton.Ghost
                text: "+" + root.session.added + " \u2212" + root.session.removed
                Accessible.name: qsTr("Lines added: %1. Lines removed: %2.").arg(root.session.added).arg(root.session.removed)
                tip: qsTr("Show the changes")
                onClicked: {
                    if (Models.SessionActions.showChanges(root.sessionId))
                        Models.AppState.openCanvas(root.sessionId, "files");
                }
            }
        }
        Item {
            id: activityAndKeys

            readonly property DosiKeys keys: dosiKeys.item as DosiKeys
            readonly property real gap: keys ? headerRow.spacing : 0

            Layout.fillWidth: true
            Layout.minimumWidth: keys?.narrowest ?? 0
            implicitWidth: (root.compact ? 0 : activityLine.implicitWidth) + gap + (keys?.widest ?? 0)
            implicitHeight: Math.max(activityLine.implicitHeight, keys?.implicitHeight ?? 0)

            ActivityLine {
                id: activityLine

                anchors.verticalCenter: parent.verticalCenter
                width: Math.max(0, activityAndKeys.width - activityAndKeys.gap - (activityAndKeys.keys ? dosiKeys.width : 0))
                visible: !root.compact && (width >= implicitWidth || width >= KodosiTheme.scaled(28))
                session: root.session
                color: root.look.inkMuted
            }
            Fade {
                id: dosiKeys

                readonly property var question: Models.Dosi.on ? Models.Dosi.terminalQuestions[root.sessionId] || null : null

                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                shown: question !== null
                duration: KodosiTheme.motionSnappy
                scale: shown ? 1 : 0.9
                sourceComponent: DosiKeys {
                    question: dosiKeys.question
                    room: activityAndKeys.width
                }

                Behavior on scale { NumberAnimation { duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot } }
            }
        }
        Loader {
            active: root.session.offersContinue === true
            visible: active
            sourceComponent: KButton {
                compact: true
                text: qsTr("Continue")
                onClicked: Models.SessionActions.continueTask(root.sessionId)
            }
        }
        HelperMarks {
            session: root.session
            visible: working && !root.compact
        }
        StatusSign {
            session: root.session
            look: root.look
            size: 12
        }
        Caption {
            Layout.fillWidth: true
            Layout.maximumWidth: Math.ceil(implicitWidth)
            color: root.session.notice ? root.look.caution : root.look.inkFaint
            text: root.lostComputer && root.power.problem || root.session.notice
                || (root.session.status === "closing" ? root.session.condition : "")
            visible: text.length > 0
        }
        Loader {
            active: root.lostComputer && root.power.away === "asleep"
            visible: active
            sourceComponent: KButton {
                compact: true
                enabled: root.power.canWake === true
                terminalLook: root.look
                opacity: root.pointed || root.active && !root.joined ? 1 : 0.6
                text: root.power.busy === "waking" ? qsTr("Waking…") : qsTr("Wake")
                variant: KButton.Ghost

                onClicked: Models.Devices.wake(root.session.hostDeviceId)
            }
        }
        Loader {
            active: root.unreachable && root.session.connected === true
            visible: active
            sourceComponent: KButton {
                compact: true
                terminalLook: root.look
                opacity: root.pointed || root.active && !root.joined ? 1 : 0.6
                text: qsTr("Try again")
                variant: KButton.Ghost

                onClicked: Models.Account.retryConnection()
            }
        }
        Loader {
            active: root.viewers.length > 0
            visible: active
            sourceComponent: AvatarStack {
                userIds: root.viewers
                size: 20
                limit: root.compact ? 0 : 3
                look: root.look
                ring: root.look.band
            }
        }
        Loader {
            active: root.problem.length > 0
            visible: active
            sourceComponent: KIconButton {
                glyph: "warning"
                size: 26
                terminalLook: root.look
                glyphColor: root.look.caution
                open: failure.opened
                Accessible.name: qsTr("Session action failed")
                onClicked: failure.toggle()

                KeyPopup {
                    id: failure
                    trailing: true
                    gap: 8
                    sourceComponent: KPopover {
                        width: Math.min(360, root.width - 16)
                        padding: 16
                        margins: 8
                        contentItem: ColumnLayout {
                            spacing: 12
                            KReadOnlyText { Layout.fillWidth: true; text: root.problem }
                            KButton {
                                text: qsTr("Dismiss")
                                compact: true
                                onClicked: root.problem = ""
                            }
                        }
                    }
                }
            }
        }
        Loader {
            active: !root.canvasOpen
            visible: active
            sourceComponent: Row {
                spacing: 6

                Loader {
                    readonly property var canvas: root.session.canvas

                    anchors.verticalCenter: parent.verticalCenter
                    readonly property bool hasCode: Models.DesktopSettings.showsCode && Models.CanvasWeb.available
                        && !root.session.noAccess && (!!canvas?.code || Models.Canvas.views[root.sessionId]?.current === "code")

                    active: !root.compact && (hasCode || (!!canvas && ((canvas.items || []).length > 0 || !!canvas.browser || !!canvas.screen)))
                    visible: active
                    sourceComponent: CanvasSwitch {
                        session: root.session
                        look: root.look
                        onPicked: section => Models.AppState.openCanvas(root.sessionId, section)
                    }
                }
                KIconButton {
                    anchors.verticalCenter: parent.verticalCenter
                    glyph: "canvas"
                    size: 26
                    terminalLook: root.look
                    Accessible.name: qsTr("Canvas")
                    onClicked: Models.AppState.openCanvas(root.sessionId)
                }
                Rectangle {
                    anchors.verticalCenter: parent.verticalCenter
                    width: 1
                    height: 14
                    color: KodosiTheme.alpha(root.look.hairline, 0.8)
                }
                SessionKeys {
                    anchors.verticalCenter: parent.verticalCenter
                    session: root.session
                    sessionId: root.sessionId
                    look: root.look
                    chatting: root.chatting
                    projectEmbedded: root.projectEmbedded
                    zoomed: root.zoomed
                    resting: !root.pointed && !root.active
                }
            }
        }
    }
    Component {
        id: faceSwitchComponent

        SegmentedPill {
            compact: true
            symbolic: true
            look: root.look
            options: [{ value: "terminal", label: qsTr("Terminal"), icon: "terminal" },
                { value: "chat", label: qsTr("Chat"), icon: "chat" }]
            currentValue: root.session.shownFace || "terminal"
            onActivated: value => root.facePicked(value)
        }
    }
}
