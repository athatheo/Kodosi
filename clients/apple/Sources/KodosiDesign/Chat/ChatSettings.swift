import KodosiBridge
import SwiftUI

/// The key among the composer's facts that opens the agent's own settings, which `/config` also opens.
struct ChatSettingsKey: View {
    let chat: SessionChat
    @Binding var open: Bool

    var body: some View {
        Button { open.toggle() } label: {
            Image(icon: .settings).font(mac: 11.5, ios: .footnote, weight: .semibold)
        }
        .buttonStyle(.factKey(open: open))
        #if os(iOS)
            .factSheet(Text("Settings", bundle: .module), isPresented: $open, detents: [.medium, .large], identifier: "chat.settings") {
                ChatSettings(chat: chat)
            }
        #else
            .kodosiPopover(isPresented: $open, arrowEdge: .top, alignment: .leading) {
                ChatSettings(chat: chat).frame(width: 400)
            }
        #endif
            .help(Text("Settings", bundle: .module))
            .accessibilityLabel(Text("Settings", bundle: .module))
            .accessibilityIdentifier("chat.settings.key")
    }
}

/// The agent's own settings, as its settings view in the terminal lists them. The agent checks
/// and saves each change, and says why when it does not take one.
struct ChatSettings: View {
    @Environment(\.theme) private var theme
    let chat: SessionChat
    @State private var finding = ""
    /// The key of the choice whose list of options is open; one list shows at a time.
    @State private var choosing: String?

    private var shown: [ChatSetting] {
        let words = finding.trimmingCharacters(in: .whitespaces)
        guard !words.isEmpty else { return chat.settings }
        return chat.settings.filter {
            $0.label.localizedCaseInsensitiveContains(words) || $0.description.localizedCaseInsensitiveContains(words)
        }
    }

    var body: some View {
        content
            .onAppear { chat.askSettings() }
            .onChange(of: finding) { choosing = nil }
            .animation(theme.motion.fade, value: chat.settings.isEmpty)
        #if os(macOS)
            .takesPopoverEscape(choosing != nil)
            .onKeyPress(.escape) {
                guard choosing != nil else { return .ignored }
                choosing = nil
                return .handled
            }
        #endif
    }

    private var content: some View {
        VStack(spacing: 6) {
            TextField(text: $finding) { Text("Find a setting", bundle: .module) }
            #if os(iOS)
                .textFieldStyle(WellTextFieldStyle())
            #else
                .textFieldStyle(WellTextFieldStyle(compact: true))
            #endif
                .accessibilityIdentifier("chat.settings.find")
            if chat.settings.isEmpty {
                ProgressView().controlSize(.small).frame(maxWidth: .infinity, minHeight: 120)
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 2) { rows }
                }
                #if os(macOS)
                .frame(maxHeight: 420)
                .fixedSize(horizontal: false, vertical: true)
                #endif
            }
        }
        #if os(iOS)
        .padding(.horizontal, 12).padding(.top, 4)
        #else
        .padding(8)
        #endif
    }

    @ContentBuilder private var rows: some View {
        let shown = shown
        ForEach(shown) { setting in
            ChatSettingRow(
                setting: setting,
                choosing: Binding(get: { choosing == setting.key }, set: { choosing = $0 ? setting.key : nil }),
            ) { chat.set(setting, to: $0) }
        }
        if shown.isEmpty, !chat.settings.isEmpty {
            Text("No setting matches", bundle: .module)
                .appTextStyle(.footnote).foregroundStyle(theme.colors.inkFaint)
                .frame(maxWidth: .infinity).padding(.vertical, 16)
        }
    }
}

/// A setting as one row: its name with its control at the end, and what it does under them. A
/// choice has a picker key, which opens the list of its options.
private struct ChatSettingRow: View {
    @Environment(\.theme) private var theme
    let setting: ChatSetting
    @Binding var choosing: Bool
    let set: (String) -> Void
    @State private var draft = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: 3) {
                row
                if !setting.description.isEmpty {
                    Text(verbatim: setting.description).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                        .multilineTextAlignment(.leading).fixedSize(horizontal: false, vertical: true)
                }
            }
            .padding(.horizontal, 8).padding(.vertical, 7)
            if let refusal = setting.refusal {
                Text(verbatim: refusal).appTextStyle(.caption).foregroundStyle(theme.colors.caution)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 8).padding(.bottom, 7)
            }
        }
        .disabled(setting.locked)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("chat.setting.\(setting.key)")
        .onAppear { draft = setting.value }
        .onChange(of: setting.value) { _, value in draft = value }
    }

    @ContentBuilder private var row: some View {
        switch setting.kind {
        case .toggle:
            Toggle(isOn: Binding(get: { setting.value == "true" }, set: { set($0 ? "true" : "false") })) { name }
                .toggleStyle(KodosiSwitchStyle())
        case .choice:
            HStack(spacing: 12) {
                name
                Spacer(minLength: 8)
                picker
            }
        case .text, .number:
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                name
                Spacer(minLength: 8)
                TextField(text: $draft) { Text(verbatim: setting.label) }
                    .labelsHidden()
                    .textFieldStyle(WellTextFieldStyle(compact: true))
                    .multilineTextAlignment(.trailing)
                    .frame(width: 150)
                #if os(iOS)
                    .keyboardType(setting.kind == .number ? .decimalPad : .default)
                #endif
                    .onSubmit {
                        if draft != setting.value {
                            set(draft)
                        }
                    }
            }
        }
    }

    private var name: some View {
        HStack(spacing: 5) {
            Text(verbatim: setting.label).appTextStyle(.body).foregroundStyle(theme.colors.ink)
                .multilineTextAlignment(.leading)
            if setting.locked {
                Image(icon: .lock.fill)
                    .font(scaled: 9, weight: .semibold).foregroundStyle(theme.colors.inkFaint)
                    .accessibilityLabel(Text("Locked", bundle: .module))
            }
        }
    }

    /// The key of a choice, as the pickers of the app's own settings: the value in use, which opens
    /// the list of the options.
    private var picker: some View {
        #if os(macOS)
            Button { choosing.toggle() } label: { pickerFace }
                .buttonStyle(.kodosi(.secondary, size: .small))
                .accessibilityLabel(Text(verbatim: setting.label))
                .accessibilityValue(Text(verbatim: setting.value))
                .kodosiDropdown(isPresented: $choosing) {
                    ChatSettingOptions(setting: setting) { option in
                        set(option)
                        choosing = false
                    } close: {
                        choosing = false
                    }
                }
        #else
            Menu {
                Picker(selection: Binding(get: { setting.value }, set: set)) {
                    ForEach(setting.options, id: \.self) { option in
                        Text(verbatim: option).tag(option)
                    }
                } label: {
                    Text(verbatim: setting.label)
                }
            } label: {
                pickerFace
            }
            .menuStyle(.button)
            .buttonStyle(.kodosi(.secondary, size: .small))
            .accessibilityLabel(Text(verbatim: setting.label))
            .accessibilityValue(Text(verbatim: setting.value))
        #endif
    }

    private var pickerFace: some View {
        HStack(spacing: 8) {
            Text(verbatim: setting.value).lineLimit(1).truncationMode(.middle).frame(maxWidth: 170)
                .fixedSize(horizontal: true, vertical: false)
            Image(icon: .chevrons).font(scaled: 9, weight: .bold).foregroundStyle(theme.colors.inkFaint)
                .accessibilityHidden(true)
        }
    }
}

#if os(macOS)
    /// The options of a choice, which the arrow keys go through and Return takes. Escape closes the
    /// list alone and leaves the settings open.
    private struct ChatSettingOptions: View {
        let setting: ChatSetting
        let pick: (String) -> Void
        let close: () -> Void
        @State private var highlighted = 0
        @FocusState private var focused: Bool

        var body: some View {
            ScrollViewReader { proxy in
                ScrollView {
                    VStack(alignment: .leading, spacing: 1) {
                        ForEach(setting.options.enumerated(), id: \.offset) { index, option in
                            Button { pick(option) } label: {
                                MenuRow(title: option, selected: option == setting.value, highlighted: index == highlighted)
                            }
                            .buttonStyle(.plain)
                            .onHover { inside in
                                if inside {
                                    highlighted = index
                                }
                            }
                            .id(index)
                            .accessibilityIdentifier("chat.setting.\(setting.key).option.\(index)")
                        }
                    }
                    .padding(6)
                }
                .frame(minWidth: 180, maxHeight: 352)
                .onChange(of: highlighted) { _, index in proxy.scrollTo(index) }
            }
            .focusable()
            .focused($focused)
            .focusEffectDisabled()
            .onKeyPress(.upArrow) { move(-1) }
            .onKeyPress(.downArrow) { move(1) }
            .onKeyPress(.return) {
                if setting.options.indices.contains(highlighted) {
                    pick(setting.options[highlighted])
                }
                return .handled
            }
            .onKeyPress(.escape) {
                close()
                return .handled
            }
            .onAppear {
                highlighted = setting.options.firstIndex(of: setting.value) ?? 0
                focused = true
            }
        }

        private func move(_ step: Int) -> KeyPress.Result {
            guard !setting.options.isEmpty else { return .ignored }
            highlighted = (highlighted + step + setting.options.count) % setting.options.count
            return .handled
        }
    }
#endif
