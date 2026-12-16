import KodosiBridge
import KodosiDesign
import SwiftUI

struct PickerRow: Identifiable, Equatable {
    enum Kind: Equatable {
        case choice, action, note
    }

    enum Icon: Equatable {
        case none, folder
        case project(String)
        case account(initial: String, key: String, signedIn: Bool, tint: Color)
        case device(ComputerPower.System?)
        case slot(KodosiIcon)
    }

    let id: String
    var kind = Kind.choice
    let title: String
    var subtitle: String?
    var detail: String?
    var icon = Icon.none
    var usage: UsageLimit?
    var loadsUsage = false
    var current = false
}

struct PickerKey<Glyph: View, Accessory: View>: View {
    @Environment(\.theme) private var theme
    let title: String
    var value: String?
    var quiet = false
    var loading = false
    let open: Bool
    let identifier: String
    let label: String
    var help: String?
    @ContentBuilder let glyph: () -> Glyph
    @ContentBuilder let accessory: () -> Accessory
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 7) {
                glyph().squash(trigger: title)
                MaxWidth(limit: 130) {
                    Text(verbatim: title)
                        .fontWeight(.medium)
                        .foregroundStyle(quiet ? theme.colors.inkMuted : theme.colors.ink)
                        .lineLimit(1).truncationMode(.middle)
                        .contentTransition(.interpolate)
                        .shimmer(loading)
                }
                accessory()
                Image(icon: .chevronDown)
                    .font(scaled: 8, weight: .bold)
                    .foregroundStyle(open ? theme.colors.accentStrong : theme.colors.inkFaint)
                    .rotationEffect(.degrees(open ? 180 : 0))
            }
            .padding(.horizontal, -3)
        }
        .buttonStyle(.kodosi(open ? .tinted : .secondary, size: .small))
        .animation(theme.motion.snappy, value: open)
        .animation(theme.motion.spring, value: title)
        .help(help ?? label)
        .accessibilityLabel(Text(verbatim: label))
        .accessibilityValue(Text(verbatim: value ?? title))
        .accessibilityAddTraits(open ? .isSelected : [])
        .accessibilityIdentifier(identifier)
    }
}

extension PickerKey where Accessory == EmptyView {
    init(
        title: String, quiet: Bool = false, loading: Bool = false, open: Bool, identifier: String, label: String,
        help: String? = nil, @ContentBuilder glyph: @escaping () -> Glyph, action: @escaping () -> Void,
    ) {
        self.init(
            title: title, quiet: quiet, loading: loading, open: open, identifier: identifier, label: label, help: help,
            glyph: glyph, accessory: { EmptyView() }, action: action,
        )
    }
}

struct LauncherPopKey<Glyph: View, Accessory: View>: View {
    @Environment(\.theme) private var theme
    @State private var hovered = false
    let title: String
    var value: String?
    var monospaced = false
    var maxWidth: CGFloat = 200
    let open: Bool
    let identifier: String
    let label: String
    var help: String?
    @ContentBuilder let glyph: () -> Glyph
    @ContentBuilder let accessory: () -> Accessory
    let action: () -> Void

    var body: some View {
        let lit = hovered || open
        let shape = RoundedRectangle(cornerRadius: Radius.sm, style: .continuous)
        Button(action: action) {
            HStack(spacing: 6) {
                glyph().squash(trigger: title)
                MaxWidth(limit: maxWidth) {
                    Text(verbatim: title)
                        .appTextStyle(monospaced ? .monoCaption : .footnote)
                        .fontWeight(.medium)
                        .foregroundStyle(theme.colors.ink)
                        .lineLimit(1).truncationMode(.middle)
                        .contentTransition(.interpolate)
                }
                accessory()
                Image(icon: .chevronDown)
                    .font(scaled: 8, weight: .bold)
                    .foregroundStyle(open ? theme.colors.accentStrong : theme.colors.inkFaint)
                    .rotationEffect(.degrees(open ? 180 : 0))
            }
            .padding(.horizontal, 8)
            .controlHeight(26)
            .background {
                if lit {
                    BezelBackground(shape: shape, fill: open ? theme.colors.accentSoft : theme.buttonFace(lit: true), bezel: .quiet)
                } else {
                    shape.fill(theme.colors.ink.opacity(theme.isDark ? 0.05 : 0.055))
                }
            }
            .touchTarget(shape)
        }
        .buttonStyle(PressScaleStyle(scale: 0.97))
        .onHover { hovered = $0 }
        .animation(theme.motion.hover, value: hovered)
        .animation(theme.motion.snappy, value: open)
        .animation(theme.motion.spring, value: title)
        .help(help ?? label)
        .accessibilityLabel(Text(verbatim: label))
        .accessibilityValue(Text(verbatim: value ?? title))
        .accessibilityAddTraits(open ? .isSelected : [])
        .accessibilityIdentifier(identifier)
    }
}

extension LauncherPopKey where Accessory == EmptyView {
    init(
        title: String, value: String? = nil, monospaced: Bool = false, maxWidth: CGFloat = 200, open: Bool,
        identifier: String, label: String, help: String? = nil,
        @ContentBuilder glyph: @escaping () -> Glyph, action: @escaping () -> Void,
    ) {
        self.init(
            title: title, value: value, monospaced: monospaced, maxWidth: maxWidth, open: open, identifier: identifier,
            label: label, help: help, glyph: glyph, accessory: { EmptyView() }, action: action,
        )
    }
}

struct LauncherFactKey<Glyph: View, Accessory: View>: View {
    @Environment(\.theme) private var theme
    let title: String
    var value: String?
    var maxWidth: CGFloat = 165
    var caution = false
    var loading = false
    let open: Bool
    let identifier: String
    let label: String
    var help: String?
    @ContentBuilder let glyph: () -> Glyph
    @ContentBuilder let accessory: () -> Accessory
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                glyph().squash(trigger: title)
                MaxWidth(limit: maxWidth) {
                    Text(verbatim: title)
                        .appTextStyle(.footnote)
                        .fontWeight(.medium)
                        .foregroundStyle(caution ? AnyShapeStyle(theme.colors.caution) : AnyShapeStyle(.primary))
                        .lineLimit(1).truncationMode(.middle)
                        .contentTransition(.interpolate)
                        .shimmer(loading)
                }
                accessory()
                Image(icon: .chevronDown)
                    .font(scaled: 8, weight: .bold)
                    .foregroundStyle(open ? theme.colors.accentStrong : theme.colors.inkFaint)
                    .rotationEffect(.degrees(open ? 180 : 0))
            }
        }
        .buttonStyle(.factKey(open: open))
        .animation(theme.motion.snappy, value: open)
        .animation(theme.motion.spring, value: title)
        .help(help ?? label)
        .accessibilityLabel(Text(verbatim: label))
        .accessibilityValue(Text(verbatim: value ?? title))
        .accessibilityAddTraits(open ? .isSelected : [])
        .accessibilityIdentifier(identifier)
    }
}

private struct MaxWidth: Layout {
    let limit: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache _: inout ()) -> CGSize {
        guard let child = subviews.first else { return .zero }
        let width = proposal.width.map { min($0, limit) } ?? limit
        return child.sizeThatFits(ProposedViewSize(width: width, height: proposal.height))
    }

    func placeSubviews(in bounds: CGRect, proposal _: ProposedViewSize, subviews: Subviews, cache _: inout ()) {
        guard let child = subviews.first else { return }
        child.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
    }
}

extension LauncherFactKey where Glyph == EmptyView, Accessory == EmptyView {
    init(
        title: String, value: String? = nil, caution: Bool = false, loading: Bool = false, open: Bool,
        identifier: String, label: String, help: String? = nil, action: @escaping () -> Void,
    ) {
        self.init(
            title: title, value: value, caution: caution, loading: loading, open: open, identifier: identifier,
            label: label, help: help, glyph: { EmptyView() }, accessory: { EmptyView() }, action: action,
        )
    }
}

extension LauncherFactKey where Accessory == EmptyView {
    init(
        title: String, value: String? = nil, caution: Bool = false, loading: Bool = false, open: Bool,
        identifier: String, label: String, help: String? = nil,
        @ContentBuilder glyph: @escaping () -> Glyph, action: @escaping () -> Void,
    ) {
        self.init(
            title: title, value: value, caution: caution, loading: loading, open: open, identifier: identifier,
            label: label, help: help, glyph: glyph, accessory: { EmptyView() }, action: action,
        )
    }
}

struct PickerList: View {
    @Environment(\.theme) private var theme
    @Namespace private var pill
    let rows: [PickerRow]
    let identifier: String
    var width: CGFloat = 300
    var subfolders = false
    var initialHighlight: String?
    let pick: (String) -> Void
    var close: (() -> Void)?
    @State private var highlighted: String?
    @State private var filter = ""
    @State private var caret: TextSelection?
    @State private var typed = false
    @FocusState private var focus: Focus?

    private enum Focus {
        case list, filter
    }

    private static let visibleRows = 7

    private var rowHeight: CGFloat {
        rows.contains { $0.subtitle != nil } ? 44 : 32
    }

    private var filters: Bool {
        typed || !filter.isEmpty || rows.count > Self.visibleRows
    }

    private var matches: [PickerRow] {
        let query = filter.trimmingCharacters(in: .whitespaces)
        guard !query.isEmpty else { return rows }
        return rows.filter { row in
            row.kind != .note && [row.title, row.subtitle, row.detail].compactMap(\.self).contains {
                $0.localizedCaseInsensitiveContains(query)
            }
        }
    }

    var body: some View {
        let matches = matches
        VStack(alignment: .leading, spacing: 0) {
            if filters {
                filterField.padding(.horizontal, 8).padding(.top, 8)
            }
            ScrollViewReader { proxy in
                ScrollView(.vertical) {
                    VStack(spacing: 2) {
                        ForEach(matches, id: \.id) { row in
                            item(row)
                                .id(row.id)
                        }
                        if matches.isEmpty {
                            Text(rows.isEmpty && subfolders ? String(localized: "No subfolders") : String(localized: "Nothing matches"))
                                .appTextStyle(.footnote).foregroundStyle(theme.colors.inkFaint)
                                .frame(maxWidth: .infinity, minHeight: rowHeight)
                        }
                    }
                    .padding(6)
                }
                .scrollIndicators(matches.count > Self.visibleRows ? .automatic : .never)
                .scrollDisabled(matches.count <= Self.visibleRows)
                .frame(height: CGFloat(min(max(rows.count, 1), Self.visibleRows)) * (rowHeight + 2) + 10)
                .onChange(of: highlighted) { _, id in
                    if let id {
                        proxy.scrollTo(id)
                    }
                }
            }
        }
        .frame(width: width)
        .focusable()
        .focused($focus, equals: .list)
        .focusEffectDisabled()
        .onKeyPress(.upArrow) { move(-1) }
        .onKeyPress(.downArrow) { move(1) }
        .onKeyPress(.return) {
            if let highlighted, matches.contains(where: { $0.id == highlighted }) {
                pick(highlighted)
            }
            return .handled
        }
        .onKeyPress(.escape) {
            guard !filter.isEmpty else { return .ignored }
            caret = nil
            filter = ""
            return .handled
        }
        .takesPopoverEscape(focus != nil && !filter.isEmpty)
        .onKeyPress(phases: .down, action: startFilter)
        .onChange(of: filter) { _, _ in
            highlighted = self.matches.first { $0.kind != .note }?.id
        }
        .onChange(of: focus) { _, focus in
            switch focus {
            case nil:
                close?()
            case .filter:
                Task { caret = TextSelection(insertionPoint: filter.endIndex) }
            case .list:
                break
            }
        }
        .onAppear {
            focus = filters ? .filter : .list
            highlighted = (rows.first { $0.id == initialHighlight } ?? rows.first(where: \.current) ?? rows.first { $0.kind != .note })?.id
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(identifier)
    }

    private var filterField: some View {
        HStack(spacing: 7) {
            Image(icon: .search).font(scaled: 11, weight: .semibold).foregroundStyle(theme.colors.inkFaint)
            TextField("Type to find", text: $filter, selection: $caret)
                .textFieldStyle(.plain)
                .appTextStyle(.footnote)
                .foregroundStyle(theme.colors.ink)
                .tint(theme.colors.accent)
                .focused($focus, equals: .filter)
                .onAppear { focus = .filter }
                .accessibilityIdentifier("\(identifier).filter")
        }
        .padding(.horizontal, 10).frame(height: 28)
        .well(Radius.sm)
    }

    private func startFilter(_ press: KeyPress) -> KeyPress.Result {
        guard focus == .list, press.modifiers.isDisjoint(with: [.command, .control, .option]),
              let character = press.characters.first, !character.isNewline, character.isLetter || character.isNumber
              || character.isPunctuation || character.isSymbol || (character == " " && !filter.isEmpty)
        else { return .ignored }
        filter += press.characters
        if filters {
            focus = .filter
        }
        typed = true
        return .handled
    }

    private func item(_ row: PickerRow) -> some View {
        let lit = row.id == highlighted && row.kind != .note
        return HStack(spacing: 10) {
            if subfolders {
                Image(icon: .folder).font(scaled: 15).foregroundStyle(theme.colors.inkMuted)
            } else {
                PickerIcon(icon: row.icon, usage: row.usage, loadsUsage: row.loadsUsage)
            }
            VStack(alignment: .leading, spacing: 1) {
                Text(verbatim: row.title)
                    .appTextStyle(.body).fontWeight(.medium)
                    .foregroundStyle(row.kind == .action ? theme.colors.accentStrong
                        : row.kind == .note ? theme.colors.inkFaint : theme.colors.ink)
                if let subtitle = row.subtitle {
                    Text(verbatim: subtitle)
                        .appTextStyle(row.icon == .folder || row.icon == .none ? .monoCaption : .footnote)
                        .foregroundStyle(row.icon == .none ? theme.colors.inkFaint : theme.colors.inkMuted)
                        .truncationMode(row.icon == .folder || row.icon == .none ? .middle : .tail)
                }
            }
            .lineLimit(1)
            Spacer(minLength: 8)
            if let usage = row.usage {
                UsagePercent(limit: usage)
            }
            if let detail = row.detail {
                Text(verbatim: detail)
                    .appTextStyle(.monoCaption).foregroundStyle(theme.colors.inkFaint)
                    .lineLimit(1).truncationMode(.middle)
                    .frame(maxWidth: 130, alignment: .trailing)
            }
            if subfolders {
                Disclosure()
            } else if row.current {
                Image(icon: .check)
                    .font(scaled: 11, weight: .bold)
                    .foregroundStyle(theme.colors.accentStrong)
                    .transition(AnyTransition.pop)
            }
        }
        .padding(.horizontal, 10)
        .frame(height: rowHeight)
        .background {
            if lit {
                SelectionPill(namespace: pill, radius: Radius.sm)
            }
        }
        .contentShape(Rectangle())
        .onHover { inside in
            if inside, row.kind != .note, highlighted != row.id {
                withAnimation(theme.motion.snappy) { highlighted = row.id }
            }
        }
        .onTapGesture {
            if row.kind != .note {
                pick(row.id)
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: [row.title, row.subtitle, row.detail, row.usage?.spoken].compactMap(\.self)
                .joined(separator: ", ")))
        .accessibilityAddTraits(row.kind == .note ? .isStaticText : row.current ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction {
            if row.kind != .note {
                pick(row.id)
            }
        }
        .accessibilityIdentifier("\(identifier).\(AccessibilityIdentifier.token(row.id))")
    }

    private func move(_ step: Int) -> KeyPress.Result {
        let choices = matches.filter { $0.kind != .note }
        guard !choices.isEmpty else { return .handled }
        let index = choices.firstIndex { $0.id == highlighted } ?? (step > 0 ? -1 : 0)
        highlighted = choices[(index + step + choices.count) % choices.count].id
        return .handled
    }
}

struct PickerIcon: View {
    let icon: PickerRow.Icon
    var usage: UsageLimit?
    var loadsUsage = false

    var body: some View {
        switch icon {
        case .none:
            EmptyView()
        case .folder:
            IconTile(symbol: .folder, tint: TileTint.teal, size: 26)
        case let .project(id):
            ProjectSigil(key: id, size: 22)
        case let .account(initial, key, signedIn, tint):
            AccountMark(initial: initial, key: key, signedIn: signedIn, size: 26, usage: usage, loading: loadsUsage, tint: tint)
        case let .device(system):
            IconTile(symbol: .computer(system), tint: TileTint.graphite, size: 26)
        case let .slot(symbol):
            SlotMark(symbol: symbol, round: symbol != .folder, size: 26)
        }
    }
}

struct AccountMark: View {
    let initial: String
    let key: String
    let signedIn: Bool
    var size: CGFloat = 26
    var usage: UsageLimit?
    var loading = false
    var tint: Color?

    var body: some View {
        let ring = max(1.5, size * 0.075)
        let ringed = usage != nil || loading
        let face = ringed ? size - 2 * (ring + max(1.25, size * 0.06)) : size
        ZStack {
            if signedIn {
                PersonAvatar(name: initial, key: key, size: face, color: tint)
            } else {
                let tint = tint ?? PersonTint.color(for: key)
                AvatarLetters(initial.uppercased(), size: face)
                    .foregroundStyle(tint)
                    .frame(width: face, height: face)
                    .overlay { Circle().strokeBorder(tint, style: StrokeStyle(lineWidth: 1.2, dash: [2.6, 2.2])) }
            }
            if ringed {
                UsageRing(limit: usage, lineWidth: ring, loading: loading)
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}

struct SlotMark: View {
    @Environment(\.theme) private var theme
    let symbol: KodosiIcon
    var round = true
    var size: CGFloat = 26

    var body: some View {
        let stroke = StrokeStyle(lineWidth: 1.2, dash: [2.6, 2.2])
        Image(icon: symbol)
            .font(.system(size: size * 0.4, weight: .bold))
            .foregroundStyle(theme.colors.accentStrong)
            .frame(width: size, height: size)
            .overlay {
                if round {
                    Circle().strokeBorder(theme.colors.accent.opacity(0.75), style: stroke)
                } else {
                    RoundedRectangle(cornerRadius: size * 0.3, style: .continuous)
                        .strokeBorder(theme.colors.accent.opacity(0.75), style: stroke)
                }
            }
            .accessibilityHidden(true)
    }
}

struct NewAccountForm: View {
    @Environment(\.theme) private var theme
    let agent: String
    let folder: String
    let error: String?
    let saving: Bool
    let add: (String) -> Void
    @State private var name = ""
    @FocusState private var focused: Bool

    private var slug: String {
        name.trimmingCharacters(in: .whitespaces).lowercased().split(separator: " ").joined(separator: "-")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 10) {
                AccountMark(initial: slug.isEmpty ? "+" : String(slug.prefix(1)), key: "\(folder)-\(slug)", signedIn: false, size: 30)
                    .animation(theme.motion.snappy, value: slug.prefix(1))
                TextField("Name", text: $name, prompt: Text("work, personal…"))
                    .focused($focused)
                    .onSubmit(submit)
                    .shimmer(saving)
                    .accessibilityLabel(Text("Account name"))
                    .accessibilityIdentifier("launcher.account.name")
                Button("Add", action: submit)
                    .buttonStyle(.kodosi(.primary))
                    .disabled(slug.isEmpty || saving)
                    .accessibilityIdentifier("launcher.account.add")
            }
            Text(verbatim: slug.isEmpty ? String(localized: "\(agent) asks you to sign in the first time.") : "\(folder)-\(slug)")
                .appTextStyle(slug.isEmpty ? .footnote : .monoCaption)
                .foregroundStyle(theme.colors.inkFaint)
                .padding(.leading, 40)
                .contentTransition(.interpolate)
                .animation(theme.motion.snappy, value: slug)
            if let error {
                Text(verbatim: error).appTextStyle(.footnote).foregroundStyle(theme.colors.caution)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.leading, 40)
                    .transition(.opacity)
            }
        }
        .padding(14)
        .frame(width: 340)
        .textFieldStyle(WellTextFieldStyle())
        .onAppear { focused = true }
    }

    private func submit() {
        guard !slug.isEmpty, !saving else { return }
        add(name)
    }
}
