import KodosiBridge
import KodosiDesign
import SwiftUI

struct SidebarDosiRow: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var hovered = false
    @State private var reacts = 0
    @State private var rings = 0

    var body: some View {
        let line = deps.dosiLine
        let calls = !deps.dosi.openQuestions.isEmpty || deps.dosi.unseen
        VStack(alignment: .leading, spacing: 0) {
            Rectangle().fill(theme.colors.hairline.mix(with: theme.colors.ground, by: 0.4)).frame(height: 1)
                .padding(.horizontal, 8).padding(.bottom, 6)
            HStack(spacing: 2) {
                Button { deps.openDosi() } label: {
                    HStack(spacing: 9) {
                        LookingDosiFace(mood: deps.dosi.mood(), follows: !deps.dosi.busy, reacts: reacts)
                            .ring(trigger: rings, color: theme.colors.accent, outline: DosiHead())
                            .fold(FoldPart.face)
                        Text(line)
                            .font(scaled: 12, design: .monospaced)
                            .foregroundStyle(calls || hovered ? theme.colors.ink : theme.colors.inkMuted)
                            .lineLimit(1).truncationMode(.tail)
                        Spacer(minLength: 4)
                        DosiTouched()
                        DosiSign()
                    }
                    .padding(.leading, 7).padding(.trailing, 4).frame(height: 32)
                    .background { Color.clear.fold(FoldPart.box) }
                    .hoverRow()
                }
                .buttonStyle(PressScaleStyle(scale: 0.98))
                .accessibilityIdentifier("sidebar.dosi")
                DosiVoiceKeys()
            }
        }
        .dosiCues(deps.dosi, reacts: $reacts, rings: $rings)
        .onHover { hovered = $0 }
        .animation(theme.motion.hover, value: hovered)
    }
}

struct RailDosiIsland: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var reacts = 0
    @State private var rings = 0

    var body: some View {
        Button { deps.openDosi() } label: {
            LookingDosiFace(mood: deps.dosi.mood(), follows: !deps.dosi.busy, reacts: reacts)
                .ring(trigger: rings, color: theme.colors.accent, outline: DosiHead())
                .fold(FoldPart.face)
                .overlay(alignment: .topTrailing) {
                    DosiSign(size: 9).offset(x: 7, y: -7)
                }
                .frame(width: 40, height: 40)
                .background { Color.clear.fold(FoldPart.box) }
                .hoverRow(radius: Radius.lg)
        }
        .buttonStyle(PressScaleStyle())
        .dosiCues(deps.dosi, reacts: $reacts, rings: $rings)
        .tip(verbatim: deps.dosiLine)
        .accessibilityLabel(Text(verbatim: "Dosi")).accessibilityValue(Text(deps.dosiLine))
        .accessibilityIdentifier("sidebar.dosi")
    }
}

struct LookingDosiFace: View {
    @Environment(\.sidebarPointer) private var pointer
    let mood: DosiFace.Mood
    var size: CGFloat = 20
    var follows = true
    var reacts = 0
    @State private var center: CGPoint?

    var body: some View {
        DosiFace(mood: mood, size: size, look: look, reacts: reacts)
            .onGeometryChange(for: CGPoint.self) { proxy in
                let frame = proxy.frame(in: .named(FoldFrames.space))
                return CGPoint(x: frame.midX, y: frame.midY)
            } action: { center = $0 }
    }

    private var look: CGPoint {
        guard follows, let center, let location = pointer?.location else { return .zero }
        let dx = location.x - center.x
        let dy = location.y - center.y
        let distance = hypot(dx, dy)
        guard distance > size * 0.6 else { return .zero }
        let strength = min(1, distance / 200)
        let step = { (value: CGFloat) in (value * 4).rounded() / 4 }
        return CGPoint(x: step(dx / distance * strength), y: step(dy / distance * strength))
    }
}

private struct DosiTouched: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme

    var body: some View {
        let touched = deps.dosi.touched
        HStack(spacing: -3) {
            ForEach(touched, id: \.key) { target in
                Group {
                    if target.kind == .terminal, let session = deps.terminal(named: target.value) {
                        AgentMark(session: session, size: 16)
                    } else if let project = deps.project(named: target.value) {
                        ProjectSigil(key: project.id, size: 16)
                    }
                }
                .transition(AnyTransition.pop)
            }
        }
        .animation(theme.motion.snappy, value: touched.map(\.key))
    }
}

private struct DosiSign: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    var size: CGFloat = 10

    var body: some View {
        ZStack {
            if !deps.dosi.openQuestions.isEmpty {
                StatusSign(form: .question, size: size).transition(AnyTransition.pop)
            } else if deps.listener.phase == .listening, deps.listener.target == nil {
                BreathingDot(color: theme.colors.danger, size: size * 0.7).transition(AnyTransition.pop)
                    .accessibilityLabel(Text("Dosi listens to a call"))
            } else if deps.dosi.unseen {
                NewDot().transition(AnyTransition.pop)
            }
        }
        .animation(theme.motion.snappy, value: deps.dosi.openQuestions.isEmpty)
        .animation(theme.motion.snappy, value: deps.listener.phase == .listening)
        .animation(theme.motion.snappy, value: deps.dosi.unseen)
    }
}

struct DosiBackButton: View {
    @Environment(AppDependencies.self) private var deps

    var body: some View {
        Button { deps.workbench.closeDosi() } label: {
            HStack(spacing: 5) {
                Image(icon: .chevronLeft).font(scaled: 10, weight: .bold)
                Text("Back")
            }
        }
        .buttonStyle(.kodosi(.secondary, size: .small))
        .tip("Back to sessions and projects")
        .accessibilityLabel(Text("Back to sessions and projects"))
        .accessibilityIdentifier("dosi.close")
    }
}

struct DosiCanvasKey: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme

    var body: some View {
        let shown = deps.showsDosiCanvas
        let news = !shown && deps.dosiCanvasNews
        IconButton(title: shown ? "Hide canvas" : "Canvas", symbol: .canvas, identifier: "dosi.canvas", active: shown) {
            deps.toggleDosiCanvas()
        }
        .overlay(alignment: .topTrailing) {
            if news {
                BreathingDot(color: theme.colors.glowOrange, size: 6).offset(x: -3, y: 3)
                    .allowsHitTesting(false)
                    .transition(AnyTransition.pop)
            }
        }
        .animation(theme.motion.snappy, value: news)
        .accessibilityValue(news ? Text("Something new") : Text(verbatim: ""))
    }
}

struct DosiNewChatButton: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var asking = false

    var body: some View {
        IconButton(title: "New chat", symbol: .compose, identifier: "dosi.new", open: asking) { asking = true }
            .disabled(deps.dosi.state == .unavailable)
            .kodosiPopover(isPresented: $asking, arrowEdge: .bottom, alignment: .trailing) {
                VStack(alignment: .leading, spacing: 10) {
                    Text("Start a new chat?").appTextStyle(.headline).foregroundStyle(theme.colors.ink)
                    Text("Dosi forgets this chat, here and on your other computers.")
                        .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).fixedSize(horizontal: false, vertical: true)
                    HStack(spacing: 6) {
                        Spacer()
                        Button("Cancel") { asking = false }
                            .buttonStyle(.kodosi(.secondary, size: .small))
                            .keyboardShortcut(.defaultAction)
                        Button("Start new chat") {
                            asking = false
                            deps.dosi.renew()
                        }
                        .buttonStyle(.kodosi(.danger, size: .small))
                        .accessibilityIdentifier("dosi.new.start")
                    }
                }
                .padding(14).frame(width: 280)
            }
    }
}

private struct DosiCue: Equatable {
    let unseen: Bool
    let questions: Int
}

private extension View {
    func dosiCues(_ dosi: DosiStore, reacts: Binding<Int>, rings: Binding<Int>) -> some View {
        onChange(of: DosiCue(unseen: dosi.unseen, questions: dosi.openQuestions.count)) { old, new in
            if new.questions > old.questions {
                rings.wrappedValue += 1
            } else if new.unseen, !old.unseen, new.questions == 0 {
                reacts.wrappedValue += 1
            }
        }
    }
}

struct SidebarResizeHandle: View {
    @Environment(AppDependencies.self) private var deps
    @State private var start: CGFloat?
    let limit: CGFloat

    var body: some View {
        Color.clear
            .frame(width: 8)
            .contentShape(Rectangle())
            .pointerStyle(.columnResize)
            .gesture(
                DragGesture(minimumDistance: 1, coordinateSpace: .global)
                    .onChanged { drag in
                        let origin = start ?? min(limit, deps.workbench.shownSidebarWidth)
                        start = origin
                        deps.workbench.resizeSidebar(to: min(limit, origin + drag.translation.width))
                    }
                    .onEnded { _ in start = nil },
            )
            .accessibilityHidden(true)
    }
}
