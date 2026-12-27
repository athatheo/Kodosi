import KodosiBridge
import KodosiDesign
import SwiftUI

@MainActor
@Observable
final class TileHover {
    var inside = false
}

struct SessionTileHeader: View {
    static let height: CGFloat = 38

    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.canvasPlace) private var canvasPlace
    let session: RuntimeSession
    let isFocused: Bool
    let projectEmbedded: Bool
    let inTitleBar: Bool
    let hover: TileHover
    let lit: Bool
    let viewers: [AvatarStack.Person]
    let fill: Color
    let isClosing: Bool
    @Binding var renaming: Bool
    var find: (() -> Void)?
    let select: () -> Void
    let close: () -> Void

    private var showsActions: Bool {
        hover.inside || lit
    }

    private var stageId: String {
        AccessibilityIdentifier.stageSession(session.id)
    }

    private var canvasOpen: Bool {
        canvasPlace.open == session.id
    }

    private var handle: HeaderHandle {
        HeaderHandle(session: session, draggable: !projectEmbedded && !renaming, select: select)
    }

    var body: some View {
        GeometryReader { room in
            header(compact: room.size.width < theme.scaled(520))
        }
        .frame(height: Self.height)
    }

    private func header(compact: Bool) -> some View {
        HStack(spacing: compact ? 6 : 9) {
            if projectEmbedded {
                SessionLocation(host: session.hostLabel, system: system, glyph: .folder, name: session.folderName)
                    .help(session.workingDir ?? session.hostLabel)
                    .modifier(handle).layoutPriority(1)
            } else {
                HStack(spacing: 9) {
                    AgentMark(session: session, size: 20, activity: session.mark(rested: .awake))
                    SessionName(session: session, renaming: $renaming, select: select, identifier: "\(stageId).name")
                }
                .modifier(handle).layoutPriority(3)
            }
            if session.canSwitchFace {
                SessionFaceSwitch(face: face, identifier: "\(stageId).face").transition(AnyTransition.pop)
            }
            if !compact, session.activity != nil || session.progress != nil {
                HeaderActivity(session: session).modifier(handle)
            }
            if !projectEmbedded {
                if !compact, session.workingHelpers > 0 {
                    HelperMarks(session: session).modifier(handle).transition(AnyTransition.pop)
                }
                if let sign = session.sign {
                    StatusSign(form: sign).modifier(handle).transition(AnyTransition.pop)
                }
                if !compact {
                    place
                }
            }
            if !compact, let changes = session.changes {
                BranchChangesKey(changes: changes) { canvasPlace.showChanges(of: session, using: deps) }
                    .accessibilityIdentifier("\(stageId).changes")
            }
            if inTitleBar {
                Color.clear.frame(minWidth: 4, maxWidth: .infinity).titleBarGap().layoutPriority(-1)
            } else {
                Color.clear.frame(minWidth: 4, maxWidth: .infinity).modifier(handle).layoutPriority(-1)
            }
            if deps.dosi.status.on, let (item, question) = deps.dosi.question(about: session.id, find: deps.terminal(named:)) {
                DosiKeys(sessionId: session.id, item: item, question: question).layoutPriority(2).transition(AnyTransition.pop)
            }
            if session.offersContinue {
                Button("Continue") { deps.sessions.continueTask(session) }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("\(stageId).continue")
                    .transition(AnyTransition.pop)
            }
            status
            if !viewers.isEmpty {
                AvatarStack(people: viewers, size: 20, limit: compact ? 0 : 3, ring: fill)
                    .help(String(localized: "Here now: \(viewers.map(\.name).joined(separator: ", "))"))
            }
            if !canvasOpen {
                SessionTileTrailingControls(
                    session: session, isFocused: isFocused, projectEmbedded: projectEmbedded,
                    showsActions: showsActions, isClosing: isClosing, compact: compact, find: find, close: close,
                )
            }
        }
        .padding(.leading, 11).padding(.trailing, canvasOpen ? 10 + CanvasBody.clearance : 6)
    }

    private var system: ComputerPower.System? {
        deps.hostSystem(session.hostDeviceId)
    }

    /// Where the session works, unless that is this Mac itself.
    @ContentBuilder
    private var place: some View {
        let host = session.kind == .remote ? session.hostLabel : nil
        if let place = session.place {
            SessionLocation(host: host, system: system, glyph: PlaceGlyph.symbol(for: place.kind), name: place.name)
                .help(session.placeLabel ?? session.hostLabel)
                .modifier(handle).layoutPriority(1)
        } else if let host {
            SessionLocation(host: host, system: system, glyph: .folder, name: nil).modifier(handle).layoutPriority(1)
        }
    }

    private var face: Binding<SessionFace> {
        Binding {
            session.shownFace
        } set: { face in
            select()
            deps.pick(face, of: session)
        }
    }

    @ContentBuilder
    private var status: some View {
        if let notice = session.notice {
            let power = session.hostOffline && !session.unreachable ? deps.power[session.hostDeviceId] : nil
            Text(power?.problem ?? notice).appTextStyle(.caption).foregroundStyle(theme.colors.caution).lineLimit(1)
                .help(power?.problem ?? "")
                .accessibilityIdentifier("\(stageId).notice")
            if session.unreachable {
                Button("Try again") { deps.account.retryConnection() }
                    .buttonStyle(.kodosi(.ghost, size: .small))
                    .resting(!showsActions)
                    .accessibilityIdentifier("\(stageId).unreachable.retry")
            }
            if power?.checkLocalNetwork == true {
                IconButton(title: "Open System Settings", symbol: .settings, identifier: "\(stageId).offline.localNetwork", size: 24) {
                    Privacy.open(.localNetwork)
                }
            }
            if let power, power.away == .asleep {
                Button(power.canWake ? "Wake" : "Waking…") { deps.power.wake(power.deviceId) }
                    .buttonStyle(.kodosi(.ghost, size: .small))
                    .disabled(!power.canWake)
                    .resting(!showsActions)
                    .accessibilityIdentifier("\(stageId).offline.wake")
            }
        }
    }
}

/// The end of a session's header and of its open canvas's header: the canvas key, and the session's menu and
/// Close. Beside a closed canvas the short switch says what the canvas holds.
struct SessionTileTrailingControls: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.canvasPlace) private var canvasPlace
    let session: RuntimeSession
    let isFocused: Bool
    let projectEmbedded: Bool
    let showsActions: Bool
    let isClosing: Bool
    var compact = false
    /// The open canvas covers the session.
    var canvasWide = false
    /// Gives the canvas the session's room or takes it back, where the stage holds both.
    var widen: ((Bool) -> Void)?
    var find: (() -> Void)?
    let close: () -> Void

    private var stageId: String {
        AccessibilityIdentifier.stageSession(session.id)
    }

    private var canvasOpen: Bool {
        canvasPlace.open == session.id
    }

    private var hasCanvas: Bool {
        !(session.canvas?.sections.isEmpty ?? true) || deps.canvas.hasCode(session)
    }

    /// The compact header has no section switch until the canvas opens.
    private var pointsToCode: Bool {
        compact && !canvasOpen && deps.canvas.waitingForCode(session)
    }

    var body: some View {
        HStack(spacing: 6) {
            if hasCanvas, !canvasOpen, !compact {
                CanvasSwitch(session: session, store: deps.canvas, chosen: nil, identifier: "\(stageId).canvas") { section in
                    canvasPlace.show(session, section)
                }
                .transition(AnyTransition.pop)
            }
            IconButton(
                title: canvasOpen ? "Hide canvas" : "Canvas",
                symbol: canvasOpen ? .canvas.fill : .canvas,
                identifier: canvasOpen ? "canvas.hide" : "\(stageId).canvasToggle",
                size: 26, active: canvasOpen,
            ) {
                if canvasOpen {
                    canvasPlace.hide()
                } else {
                    canvasPlace.show(session, pointsToCode ? .code : nil)
                }
            }
            .overlay(alignment: .topTrailing) {
                if pointsToCode {
                    BreathingDot(color: theme.colors.glowOrange, size: 6).offset(x: -1, y: 1)
                        .allowsHitTesting(false)
                }
            }
            Rectangle()
                .fill(theme.colors.hairline.opacity(0.8))
                .frame(width: 1, height: 14)
            HStack(spacing: 0) {
                SessionActions(session: session, stageId: stageId, isFocused: isFocused, projectEmbedded: projectEmbedded,
                               canvasWide: canvasWide, widen: widen, find: find)
                IconButton(title: "Close session", symbol: .close, identifier: "\(stageId).close", size: 26, destructive: true, action: close)
                    .disabled(!session.canClose || isClosing)
            }
            .resting(!showsActions)
        }
        .animation(theme.motion.snappy, value: hasCanvas)
    }
}

extension View {
    /// The keys of a tile you are not working in stand back.
    func resting(_ rests: Bool) -> some View {
        opacity(rests ? 0.6 : 1)
    }
}

/// A part of the header that brings the session to work with a press, and moves it with a drag.
private struct HeaderHandle: ViewModifier {
    let session: RuntimeSession
    let draggable: Bool
    let select: () -> Void

    func body(content: Content) -> some View {
        content.frame(maxHeight: .infinity)
            .contentShape(Rectangle())
            .onTapGesture(perform: select)
            .sessionDrag(session, when: draggable)
    }
}

private struct HeaderActivity: View {
    @Environment(\.theme) private var theme
    let session: RuntimeSession

    var body: some View {
        ViewThatFits(in: .horizontal) {
            line
            line.frame(minWidth: theme.scaled(28), idealWidth: theme.scaled(28), maxWidth: .infinity, alignment: .leading)
            Color.clear.frame(width: 0, height: 0)
        }
        .help(session.activity ?? "")
    }

    private var line: some View {
        SessionActivityText(session: session).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
    }
}

private struct SessionName: View {
    @Environment(\.theme) private var theme
    let session: RuntimeSession
    @Binding var renaming: Bool
    let select: () -> Void
    let identifier: String
    @State private var hovered = false

    var body: some View {
        if renaming {
            SessionNameField(session: session, renaming: $renaming)
                .appTextStyle(.subhead).foregroundStyle(theme.colors.ink)
                .padding(.horizontal, 6).frame(minWidth: 120, maxWidth: 260).controlHeight(24)
                .background(theme.colors.well, in: RoundedRectangle(cornerRadius: Radius.xs, style: .continuous))
                .accessibilityIdentifier(identifier)
        } else if session.isOwner {
            Button {
                select()
                renaming = true
            } label: {
                GhostKeyFace(lit: hovered) { name }
            }
            .buttonStyle(.plain)
            .onHover { hovered = $0 }
            .animation(theme.motion.hover, value: hovered)
            .help(String(localized: "Rename"))
            .accessibilityHint(Text("Renames the session"))
            .accessibilityIdentifier(identifier)
        } else {
            name
        }
    }

    private var name: some View {
        Text(session.name).appTextStyle(.subhead).foregroundStyle(theme.colors.ink).lineLimit(1)
            .contentTransition(.interpolate)
    }
}
