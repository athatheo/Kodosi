import KodosiBridge
import KodosiDesign
import SwiftUI

struct EffortMeter: View {
    @Environment(\.theme) private var theme
    @Namespace private var thumb
    let levels: [AgentOption]
    let current: String?
    var auto = true
    var identifier = "launcher.effort"
    let pick: (String?) -> Void
    @State private var hovered: String?

    private var level: Int? {
        levels.firstIndex { $0.id == current }
    }

    private var shown: String {
        let effort = hovered ?? current ?? LauncherMenu.standard
        return levels.first { $0.id == effort }?.label ?? String(localized: "Model's own level")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("Effort").appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                Spacer()
                Text(verbatim: shown).appTextStyle(.footnote).fontWeight(.medium).foregroundStyle(theme.colors.inkMuted)
                    .contentTransition(.interpolate)
                    .animation(theme.motion.hover, value: shown)
            }
            HStack(spacing: 2) {
                if auto {
                    segment(nil, label: String(localized: "Auto")) {
                        Text("Auto").appTextStyle(.caption).padding(.horizontal, 6)
                    }
                }
                ForEach(levels.enumerated(), id: \.element.id) { index, option in
                    segment(option.id, label: option.label) {
                        RoundedRectangle(cornerRadius: 1.5, style: .continuous)
                            .fill(level.map { index <= $0 } == true ? theme.colors.accent : theme.colors.ink.opacity(0.22))
                            .frame(width: 6, height: 5 + 11 * CGFloat(index) / CGFloat(max(levels.count - 1, 1)))
                            .frame(height: 18, alignment: .bottom)
                            .animation(theme.motion.snappy, value: level)
                    }
                }
            }
            .padding(3)
            .wellCapsule()
        }
        .padding(.horizontal, 14).padding(.top, 10).padding(.bottom, 12)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text("Effort"))
        .accessibilityIdentifier(identifier)
    }

    private func segment(_ effort: String?, label: String, @ContentBuilder content: () -> some View) -> some View {
        MeterSegment(
            option: effort, label: label, selected: effort == current, identifier: identifier, thumb: thumb, hovered: $hovered,
            pick: pick, content: content(),
        )
    }
}

struct ContextMeter: View {
    @Environment(\.theme) private var theme
    @Namespace private var thumb
    let contexts: [ModelContext]
    let current: String?
    var auto = true
    var identifier = "launcher.context"
    let pick: (String?) -> Void
    @State private var hovered: String?

    private var shown: ModelContext? {
        contexts.first { $0.id == (hovered ?? current) }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("Context window").appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                Spacer()
                Text(verbatim: shown?.label ?? String(localized: "Model's own window"))
                    .appTextStyle(.footnote).fontWeight(.medium).foregroundStyle(theme.colors.inkMuted)
                    .contentTransition(.interpolate)
                    .animation(theme.motion.hover, value: shown?.id)
            }
            HStack(spacing: 2) {
                if auto {
                    segment(nil, label: String(localized: "Auto"))
                }
                ForEach(contexts) { context in
                    segment(context.id, label: context.label)
                }
            }
            .padding(3)
            .wellCapsule()
            if contexts.contains(where: \.costsMore) {
                Text("Costs more with this model.")
                    .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                    .fixedSize(horizontal: false, vertical: true)
                    .opacity(shown?.costsMore == true ? 1 : 0)
                    .accessibilityHidden(shown?.costsMore != true)
                    .animation(theme.motion.hover, value: shown?.costsMore)
            }
        }
        .padding(.horizontal, 14).padding(.top, 10).padding(.bottom, 12)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text("Context window"))
        .accessibilityIdentifier(identifier)
    }

    private func segment(_ context: String?, label: String) -> some View {
        MeterSegment(
            option: context, label: label, selected: context == current, identifier: identifier, thumb: thumb, hovered: $hovered,
            pick: pick, content: Text(verbatim: label).appTextStyle(.caption).padding(.horizontal, 6),
        )
    }
}

/// A nil option is Auto, which leaves the choice to the model.
private struct MeterSegment<Content: View>: View {
    @Environment(\.theme) private var theme
    let option: String?
    let label: String
    let selected: Bool
    let identifier: String
    let thumb: Namespace.ID
    @Binding var hovered: String?
    let pick: (String?) -> Void
    let content: Content

    private var key: String {
        option ?? LauncherMenu.standard
    }

    var body: some View {
        Button { pick(option) } label: {
            content
                .foregroundStyle(selected ? theme.colors.ink : theme.colors.inkMuted)
                .frame(minWidth: 30, maxWidth: option == nil ? nil : .infinity)
                .frame(height: 26)
                .background {
                    if selected {
                        RaisedBackground(shape: Capsule(), fill: theme.colors.raised, elevation: .resting)
                            .matchedGeometryEffect(id: "thumb", in: thumb)
                    }
                }
                .contentShape(Capsule())
        }
        .buttonStyle(PressScaleStyle())
        .onHover { inside in
            if inside {
                hovered = key
            } else if hovered == key {
                hovered = nil
            }
        }
        .help(label)
        .accessibilityLabel(Text(verbatim: label))
        .accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
        .accessibilityIdentifier("\(identifier).\(AccessibilityIdentifier.token(key))")
    }
}

struct LauncherModelMenu: View {
    @Environment(\.theme) private var theme
    let plan: LaunchPlan
    let fast: Bool
    let directory: String?
    let loading: Bool
    let pick: (String) -> Void
    let choose: ((inout AgentPick) -> Void) -> Void
    let close: () -> Void

    var body: some View {
        VStack(spacing: 0) {
            PickerList(
                rows: LauncherMenu.model.rows(plan, recents: [], directory: directory, loading: loading),
                identifier: "launcher.list.model", width: 290, pick: pick, close: close,
            )
            if !plan.efforts.isEmpty {
                Rectangle().fill(theme.colors.hairline.opacity(0.6)).frame(height: 0.5)
                EffortMeter(levels: plan.efforts, current: plan.effortId) { effort in
                    choose { $0.effort = effort }
                    close()
                }
            }
            if !plan.contexts.isEmpty {
                Rectangle().fill(theme.colors.hairline.opacity(0.6)).frame(height: 0.5)
                ContextMeter(contexts: plan.contexts, current: plan.contextId) { context in
                    choose { $0.context = context }
                    close()
                }
            }
            if fast {
                Rectangle().fill(theme.colors.hairline.opacity(0.6)).frame(height: 0.5)
                FastSwitch(isOn: plan.fast) { isOn in
                    choose { $0.fast = isOn }
                    close()
                }
            }
        }
        .frame(width: 290)
    }
}

struct FastSwitch: View {
    @Environment(\.theme) private var theme
    let isOn: Bool
    let turn: (Bool) -> Void

    var body: some View {
        Toggle(isOn: Binding(get: { isOn }, set: { turn($0) })) {
            VStack(alignment: .leading, spacing: 2) {
                Text("Fast mode").appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                Text("Answers faster and costs more.").appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(.horizontal, 14).padding(.top, 10).padding(.bottom, 12)
        .accessibilityIdentifier("launcher.fast")
    }
}
