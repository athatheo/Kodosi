import KodosiBridge
import KodosiDesign
import SwiftUI

struct PromptCursor: View {
    let line: String

    var body: some View {
        CursorBlock(width: 9, height: 18, blink: .typing).id(line)
    }
}

struct AgentTabs: View {
    struct Item: Identifiable, Equatable {
        let id: String
        let kind: AgentKind
        let installed: Bool

        var title: String {
            kind == .shell ? String(localized: "Terminal") : kind.label
        }
    }

    @Environment(\.theme) private var theme
    @Namespace private var tab
    let items: [Item]
    let selection: String
    let hidden: Int
    @Binding var showsAll: Bool
    let select: (String) -> Void

    private var agents: [Item] {
        items.filter { $0.kind != .shell }
    }

    private var shell: Item? {
        items.first { $0.kind == .shell }
    }

    var body: some View {
        HStack(alignment: .bottom, spacing: 2) {
            if !agents.isEmpty {
                ViewThatFits(in: .horizontal) {
                    agentMarks
                    ScrollViewReader { reader in
                        SteadyScrollView(.horizontal) { agentMarks.padding(.horizontal, 8) }
                            .scrollIndicators(.never)
                            .onChange(of: selection, initial: true) { _, id in
                                reader.scrollTo(id, anchor: .center)
                            }
                    }
                }
                .fixedSize(horizontal: false, vertical: true)
            }
            if hidden > 0 {
                Button {
                    withAnimation(theme.motion.spring) { showsAll.toggle() }
                } label: {
                    Image(icon: .add)
                        .font(.system(size: 11, weight: .bold))
                        .rotationEffect(.degrees(showsAll ? 45 : 0))
                        .foregroundStyle(theme.colors.inkMuted)
                        .frame(width: 30, height: 30)
                        .hoverRow(radius: Radius.sm)
                        .padding(.bottom, 2)
                }
                .buttonStyle(PressScaleStyle())
                .help(showsAll ? String(localized: "Hide agents that are not on this Mac")
                    : String(localized: "Show \(hidden) more agents"))
                .accessibilityLabel(Text("More agents"))
                .accessibilityIdentifier("launcher.more")
            }
            if let shell {
                if !agents.isEmpty || hidden > 0 {
                    Rectangle()
                        .fill(theme.colors.hairline)
                        .frame(width: 1, height: 16)
                        .padding(.horizontal, 4)
                        .padding(.bottom, 9)
                }
                mark(shell).transition(AnyTransition.pop)
            }
        }
        .animation(theme.motion.spring, value: items.map(\.id))
        .animation(theme.motion.snappy, value: selection)
    }

    private var agentMarks: some View {
        HStack(alignment: .bottom, spacing: 2) {
            ForEach(agents) { item in
                mark(item).id(item.id).transition(AnyTransition.pop)
            }
        }
    }

    private func mark(_ item: Item) -> some View {
        let selected = item.id == selection
        return Button {
            select(item.id)
        } label: {
            HStack(spacing: 7) {
                AgentMark(kind: item.kind, size: 18, activity: item.installed ? .awake : .asleep)
                    .squash(trigger: selected, when: selected)
                if selected {
                    Text(item.title).appTextStyle(.subhead).fixedSize()
                        .foregroundStyle(item.installed ? theme.colors.ink : theme.colors.inkMuted)
                        .transition(.opacity.combined(with: .offset(x: -6)))
                }
            }
            .padding(.horizontal, selected ? 12 : 8)
            .frame(height: selected ? 34 : 30)
            .background {
                if selected {
                    TabShape(radius: 9, flare: 8)
                        .fill(theme.colors.terminal)
                        .matchedGeometryEffect(id: "tab", in: tab)
                }
            }
            .hoverRow(radius: Radius.sm, selected: selected)
            .padding(.bottom, selected ? 0 : 2)
        }
        .buttonStyle(PressScaleStyle(scale: 0.96))
        .help(item.installed ? item.title : String(localized: "\(item.title) is not on this Mac"))
        .accessibilityLabel(Text(item.title))
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("launcher.agent.\(item.id)")
    }
}

struct LauncherViewSwitch: View {
    @Environment(\.theme) private var theme
    @Namespace private var thumb
    let chat: Bool
    let pick: (Bool) -> Void

    var body: some View {
        HStack(spacing: 2) {
            segment(.chat, isChat: true)
            segment(.terminal, isChat: false)
        }
        .padding(3)
        .wellCapsule()
        .animation(theme.motion.snappy, value: chat)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text("Opens in"))
        .accessibilityIdentifier("launcher.view")
    }

    private func segment(_ face: SessionFace, isChat: Bool) -> some View {
        let selected = chat == isChat
        return Button {
            if !selected {
                pick(isChat)
            }
        } label: {
            HStack(spacing: 5) {
                Image(icon: selected ? face.symbol.fill : face.symbol)
                    .font(scaled: 11, weight: .semibold)
                if selected {
                    Text(face.label)
                        .appTextStyle(.caption)
                        .fontWeight(.medium)
                        .fixedSize()
                        .transition(.opacity)
                }
            }
            .foregroundStyle(selected ? theme.colors.ink : theme.colors.inkMuted)
            .padding(.horizontal, selected ? 9 : 7)
            .controlHeight(24)
            .background {
                if selected {
                    RaisedBackground(shape: Capsule(), fill: theme.colors.raised, elevation: .resting)
                        .matchedGeometryEffect(id: "view-thumb", in: thumb)
                }
            }
            .contentShape(Capsule())
        }
        .buttonStyle(PressScaleStyle(scale: 0.96))
        .help(face.label)
        .accessibilityLabel(Text(face.label))
        .accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
        .accessibilityIdentifier(isChat ? "launcher.view.chat" : "launcher.view.terminal")
    }
}

nonisolated struct TabShape: Shape {
    let radius: CGFloat
    let flare: CGFloat

    func path(in rect: CGRect) -> Path {
        var path = Path()
        path.move(to: CGPoint(x: rect.minX - flare, y: rect.maxY))
        path.addQuadCurve(to: CGPoint(x: rect.minX, y: rect.maxY - flare), control: CGPoint(x: rect.minX, y: rect.maxY))
        path.addLine(to: CGPoint(x: rect.minX, y: rect.minY + radius))
        path.addQuadCurve(to: CGPoint(x: rect.minX + radius, y: rect.minY), control: CGPoint(x: rect.minX, y: rect.minY))
        path.addLine(to: CGPoint(x: rect.maxX - radius, y: rect.minY))
        path.addQuadCurve(to: CGPoint(x: rect.maxX, y: rect.minY + radius), control: CGPoint(x: rect.maxX, y: rect.minY))
        path.addLine(to: CGPoint(x: rect.maxX, y: rect.maxY - flare))
        path.addQuadCurve(to: CGPoint(x: rect.maxX + flare, y: rect.maxY), control: CGPoint(x: rect.maxX, y: rect.maxY))
        path.closeSubpath()
        return path
    }
}
