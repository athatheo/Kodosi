import KodosiBridge
import SwiftUI

/// The key of the facts row that opens the agent's own settings, which `/config` also opens.
struct ChatSettingsKey: View {
    @Environment(\.theme) private var theme
    let chat: TerminalChat
    @Binding var open: Bool

    var body: some View {
        Button { open.toggle() } label: {
            Image(systemName: "gearshape")
                .font(scaled: 12, weight: .semibold)
                .foregroundStyle(open ? theme.colors.accentStrong : theme.colors.inkMuted)
                .padding(.horizontal, -3)
        }
        .buttonStyle(.kodosi(open ? .tinted : .secondary, size: .small))
        .animation(theme.motion.snappy, value: open)
        #if os(iOS)
            .sheet(isPresented: $open) {
                NavigationStack {
                    ChatSettings(chat: chat)
                        .navigationTitle(Text("Settings", bundle: .module))
                        .navigationBarTitleDisplayMode(.inline)
                        .toolbar {
                            ToolbarItem(placement: .confirmationAction) {
                                Button { open = false } label: { Text("Done", bundle: .module) }
                            }
                        }
                }
                .presentationDetents([.medium, .large])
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
    let chat: TerminalChat
    @State private var finding = ""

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
            .animation(theme.motion.fade, value: chat.settings.isEmpty)
    }

    private var content: some View {
        #if os(iOS)
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 2) { rows }.padding(.horizontal, 12).padding(.bottom, 12)
            }
            .searchable(text: $finding, prompt: Text("Find a setting", bundle: .module))
            .overlay { waiting }
        #else
            VStack(spacing: 6) {
                TextField(text: $finding) { Text("Find a setting", bundle: .module) }
                    .textFieldStyle(WellTextFieldStyle(compact: true))
                    .accessibilityIdentifier("chat.settings.find")
                if chat.settings.isEmpty {
                    waiting
                } else {
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 2) { rows }
                    }
                    .frame(maxHeight: 420)
                    .fixedSize(horizontal: false, vertical: true)
                }
            }
            .padding(8)
        #endif
    }

    @ContentBuilder private var rows: some View {
        let shown = shown
        ForEach(shown) { setting in
            ChatSettingRow(setting: setting) { chat.set(setting, to: $0) }
        }
        if shown.isEmpty, !chat.settings.isEmpty {
            Text("No setting matches", bundle: .module)
                .appTextStyle(.footnote).foregroundStyle(theme.colors.inkFaint)
                .frame(maxWidth: .infinity).padding(.vertical, 16)
        }
    }

    @ContentBuilder private var waiting: some View {
        if chat.settings.isEmpty {
            ProgressView().controlSize(.small).frame(maxWidth: .infinity, minHeight: 120)
        }
    }
}

/// A setting as one row: its name with its value at the end, and what it does under them. A choice
/// opens its options under the row.
private struct ChatSettingRow: View {
    @Environment(\.theme) private var theme
    let setting: ChatSetting
    let set: (String) -> Void
    @State private var draft = ""
    @State private var choosing = false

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
            if choosing {
                options.padding(.leading, 8).padding(.bottom, 6).transition(AnyTransition.unfold)
            }
            if let refusal = setting.refusal {
                Text(verbatim: refusal).appTextStyle(.caption).foregroundStyle(theme.colors.caution)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 8).padding(.bottom, 7)
            }
        }
        .disabled(setting.locked)
        .animation(theme.motion.snappy, value: choosing)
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
            Button { choosing.toggle() } label: {
                HStack(alignment: .firstTextBaseline, spacing: 12) {
                    name.layoutPriority(1)
                    Spacer(minLength: 8)
                    Text(verbatim: setting.value).appTextStyle(.body).foregroundStyle(theme.colors.inkMuted)
                        .lineLimit(1).truncationMode(.middle).frame(maxWidth: 190, alignment: .trailing)
                        .fixedSize(horizontal: true, vertical: false)
                    Image(systemName: "chevron.down").font(scaled: 9, weight: .bold)
                        .foregroundStyle(choosing ? theme.colors.accentStrong : theme.colors.inkFaint)
                        .rotationEffect(.degrees(choosing ? 180 : 0))
                        .accessibilityHidden(true)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityValue(Text(verbatim: setting.value))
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
                Image(systemName: "lock.fill")
                    .font(scaled: 9, weight: .semibold).foregroundStyle(theme.colors.inkFaint)
                    .accessibilityLabel(Text("Locked", bundle: .module))
            }
        }
    }

    private var options: some View {
        VStack(alignment: .leading, spacing: 1) {
            ForEach(setting.options, id: \.self) { option in
                Button {
                    set(option)
                    choosing = false
                } label: {
                    MenuRow(title: option, selected: option == setting.value)
                }
                .buttonStyle(.plain)
            }
        }
        .padding(4)
        .well(Radius.md)
    }
}
