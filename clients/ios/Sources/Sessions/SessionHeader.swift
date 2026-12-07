import KodosiBridge
import KodosiDesign
import SwiftUI

struct SessionTitle: View {
    @Environment(\.theme) private var theme
    let session: RuntimeSession
    let system: ComputerPower.System?
    let sign: StatusSign.Form?
    let unreachable: Bool
    let rename: (() -> Void)?
    let reconnect: () -> Void
    let showChanges: () -> Void

    var body: some View {
        HStack(spacing: 10) {
            title
            if let changes = session.changes {
                BranchChangesKey(changes: changes, show: showChanges)
                    .accessibilityIdentifier("terminal.header.changes")
            }
            if unreachable, session.isConnected {
                Button("Try again", action: reconnect)
                    .buttonStyle(.kodosi(.tinted, size: .small))
                    .fixedSize()
                    .accessibilityIdentifier("terminal.header.retry")
            }
        }
    }

    @ContentBuilder
    private var title: some View {
        if let rename {
            Button(action: rename) { label.frame(minHeight: 44).contentShape(Rectangle()) }
                .buttonStyle(PressScaleStyle(scale: 0.97))
                .accessibilityHint(Text("Renames the session"))
                .accessibilityIdentifier("terminal.header")
        } else {
            label
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("terminal.header")
        }
    }

    private var label: some View {
        HStack(spacing: 9) {
            AgentMark(session: session, size: 22, activity: session.mark(rested: .awake))
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 5) {
                    if rename != nil {
                        GhostKeyFace { name }
                    } else {
                        name
                    }
                    if session.workingHelpers > 0 {
                        HelperMarks(session: session).transition(AnyTransition.pop)
                    }
                    if let sign {
                        StatusSign(form: sign).transition(AnyTransition.pop)
                    }
                }
                ZStack(alignment: .leading) {
                    caption(of: captionKind)
                        .id(captionKind)
                        .transition(.opacity)
                }
                .appTextStyle(.caption)
                .lineLimit(1)
            }
        }
        .animation(theme.motion.soft, value: session.name)
        .animation(theme.motion.snappy, value: sign)
        .animation(theme.motion.snappy, value: session.workingHelpers > 0)
        .animation(theme.motion.fade, value: captionKind)
    }

    private var name: some View {
        Text(session.name)
            .appTextStyle(.subhead)
            .foregroundStyle(theme.colors.ink)
            .lineLimit(1)
            .contentTransition(.interpolate)
    }

    private enum Caption: Hashable {
        case offline, away, notice(String), state(String), activity, place(String?)
    }

    private var captionKind: Caption {
        if unreachable {
            .offline
        } else if session.isConnected, session.status == .offline {
            .away
        } else if session.isConnected, let notice = session.message {
            .notice(notice)
        } else if !session.isConnected {
            .state(session.statusLabel)
        } else if session.activity != nil || session.progress != nil {
            .activity
        } else {
            .place(session.place?.name ?? session.folderName)
        }
    }

    @ContentBuilder
    private func caption(of kind: Caption) -> some View {
        switch kind {
        case .offline:
            Text("Offline")
                .foregroundStyle(theme.colors.caution)
        case .away:
            Text(session.statusLabel)
                .foregroundStyle(theme.colors.caution)
        case let .notice(notice):
            Text(notice)
                .foregroundStyle(theme.colors.caution)
        case let .state(label):
            Text(label)
                .foregroundStyle(session.isTroubled ? theme.colors.caution : theme.colors.inkFaint)
        case .activity:
            SessionActivityText(session: session)
                .foregroundStyle(theme.colors.inkMuted)
        case .place:
            if let place = session.place {
                SessionLocation(
                    host: session.kind == .remote ? session.hostLabel : nil,
                    system: system,
                    glyph: PlaceGlyph.symbol(for: place.kind),
                    name: place.name,
                )
            } else {
                SessionLocation(host: session.hostLabel, system: system, glyph: .folder, name: session.folderName)
            }
        }
    }
}

struct SessionMenu: View {
    @Environment(\.theme) private var theme
    let session: RuntimeSession
    @Binding var prompt: SessionPrompt?
    @Binding var showsSharing: Bool
    var capped = false
    var find: (() -> Void)?
    let interrupt: () -> Void
    let openBrowser: () -> Void
    let openScreen: () -> Void
    let addFile: () -> Void

    var body: some View {
        Menu {
            if let find {
                Button("Find in chat", icon: .search, action: find)
                    .accessibilityIdentifier("terminal.menu.find")
            }
            if let live = session.programLive {
                AgentMenuSection(session: session, live: live, nested: true)
            }
            if session.canControl {
                Section {
                    Button("Open Browser", icon: .browserA, action: openBrowser)
                        .accessibilityIdentifier("terminal.menu.browser")
                    if session.showsScreen == true {
                        Button("Open Screen", icon: CanvasSymbol.screen, action: openScreen)
                            .accessibilityIdentifier("terminal.menu.screen")
                    }
                    Button("Add a File…", icon: CanvasSymbol.addFile, action: addFile)
                        .accessibilityIdentifier("terminal.menu.addFile")
                }
            }
            Section {
                if session.isOwner {
                    Button("Rename", icon: .edit) { prompt = .rename(session) }
                        .accessibilityIdentifier("terminal.menu.rename")
                    Button("Share…", icon: .share) { showsSharing = true }
                        .accessibilityIdentifier("terminal.menu.sharing")
                } else {
                    Button("Sharing", icon: .shared) { showsSharing = true }
                        .accessibilityIdentifier("terminal.menu.sharing")
                }
                if session.canControl {
                    Button("Interrupt", icon: .stop.fill, action: interrupt)
                        .accessibilityIdentifier("terminal.menu.interrupt")
                }
            }
            if session.canLeave || session.canClose {
                Divider()
            }
            if session.canLeave {
                Button("Leave", icon: .leave, role: .destructive) { prompt = .leave(session) }
                    .accessibilityIdentifier("terminal.menu.leave")
            }
            if session.canClose {
                Button("Close session", icon: .close, role: .destructive) { prompt = .closing(session) }
                    .accessibilityIdentifier("terminal.menu.close")
            }
        } label: {
            if capped {
                Image(icon: .menu)
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(theme.colors.accentStrong)
                    .modifier(TerminalCapFace(highlighted: false, fills: true))
            } else {
                ActionsKey(lit: false).touchTarget()
            }
        }
        .menuStyle(.button)
        .buttonStyle(PressScaleStyle(scale: 0.9))
        .loadsAgentModels(of: session)
        .accessibilityLabel(Text("Session actions"))
        .accessibilityIdentifier("terminal.menu")
    }
}
