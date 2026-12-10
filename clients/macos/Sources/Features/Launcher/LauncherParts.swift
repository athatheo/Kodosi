import KodosiBridge
import KodosiDesign
import SwiftUI

struct LauncherCommandLine<Folder: View, Choices: View>: View {
    @Environment(\.theme) private var theme
    let info: AgentInfo?
    @Binding var prompt: String
    let hint: String
    let focus: Int
    let submit: () -> Void
    @ContentBuilder let folder: () -> Folder
    @ContentBuilder let choices: () -> Choices

    var body: some View {
        FlowLayout(spacing: 6) {
            folder()
            Text(verbatim: "❯")
                .foregroundStyle(theme.colors.accent)
                .controlHeight(PromptTextView.rowHeight)
            if let info {
                if info.installed {
                    Text(verbatim: info.program)
                        .foregroundStyle(info.kind.commandInk(in: theme))
                        .controlHeight(PromptTextView.rowHeight)
                    choices()
                } else {
                    Text(verbatim: info.install)
                        .foregroundStyle(theme.colors.inkMuted)
                        .controlHeight(PromptTextView.rowHeight)
                    PromptCursor(line: info.install)
                        .controlHeight(PromptTextView.rowHeight)
                }
            }
            if info?.installed ?? true {
                PromptField(
                    text: $prompt, hint: hint,
                    label: info == nil ? String(localized: "Command") : String(localized: "First prompt"),
                    focus: focus, submit: submit,
                )
                .layoutValue(key: FillsRow.self, value: info == nil ? max(120, PromptTextView.width(hint: hint, theme: theme)) : .infinity)
                .accessibilityIdentifier("launcher.prompt")
            }
        }
        .font(Font(PromptTextView.font(theme) as CTFont))
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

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

    var body: some View {
        HStack(alignment: .bottom, spacing: 2) {
            ForEach(items) { item in
                mark(item).transition(AnyTransition.pop)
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
        }
        .animation(theme.motion.spring, value: items.map(\.id))
    }

    private func mark(_ item: Item) -> some View {
        let selected = item.id == selection
        return Button {
            withAnimation(theme.motion.snappy) { select(item.id) }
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

struct ComputerKey: View {
    @Environment(\.theme) private var theme
    let name: String
    let system: ComputerPower.System?
    let open: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 5) {
                Image(icon: .computer(system)).squash(trigger: name)
                Text(verbatim: name).lineLimit(1).truncationMode(.middle).contentTransition(.interpolate)
                Image(icon: .chevronDown)
                    .font(scaled: 8, weight: .bold)
                    .rotationEffect(.degrees(open ? 180 : 0))
            }
            .padding(.horizontal, -3)
        }
        .buttonStyle(.kodosi(open ? .tinted : .ghost, size: .small))
        .animation(theme.motion.snappy, value: open)
        .help(String(localized: "Computer"))
        .accessibilityLabel(Text("Computer"))
        .accessibilityValue(Text(verbatim: name))
        .accessibilityIdentifier("launcher.computer")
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
