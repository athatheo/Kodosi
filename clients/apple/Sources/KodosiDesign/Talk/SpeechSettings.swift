import KodosiBridge
import SwiftUI

public struct SpeechSettings: View {
    @Environment(\.theme) private var theme
    private let account = SpeechAccount.shared
    private let symbol: KodosiIcon?
    @State private var editing = false
    @State private var key = ""
    @State private var region = "us"
    @State private var voice = ""
    @State private var saving = Attempt()

    /// With a symbol, the row leads with its tile.
    public init(symbol: KodosiIcon? = nil) {
        self.symbol = symbol
    }

    private var speech: SpeechAccount.State { account.state }

    public var body: some View {
        let title = String(localized: "Use Soniox for speech", bundle: .module)
        ListGroup {
            if editing, !speech.enabled {
                ListRow(title, symbol: symbol, tint: TileTint.teal)
            } else {
                SwitchRow(title, symbol: symbol, tint: TileTint.teal, isOn: Binding(get: { speech.enabled }, set: { on in
                    if on {
                        edit()
                    } else {
                        dismiss()
                        save(false)
                    }
                }))
                .accessibilityIdentifier("speech.enabled")
            }
            if editing || speech.configured {
                VStack(alignment: .leading, spacing: 12) {
                    if editing || speech.enabled {
                        Text("Soniox receives your audio and the text it reads aloud. It bills you directly. Your key and settings sync to your approved devices with end-to-end encryption.", bundle: .module)
                            .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).fixedSize(horizontal: false, vertical: true)
                    }
                    if editing {
                        HStack {
                            Text("Project region", bundle: .module).appTextStyle(.body)
                            Spacer()
                            MenuPicker(
                                title: "Project region", selection: $region, values: ["us", "eu", "jp", "in"],
                                label: { code in Locale.current.localizedString(forRegionCode: code.uppercased()) ?? code.uppercased() },
                                identifier: "speech.region",
                            )
                            .accessibilityLabel(Text("Project region", bundle: .module))
                        }
                        SecureField(text: $key) {
                            Text(requiresKey ? "Soniox API key" : "Replace API key", bundle: .module)
                        }
                        .textFieldStyle(WellTextFieldStyle()).privacySensitive().accessibilityIdentifier("speech.key")
                        .autocorrectionDisabled()
                        #if os(iOS)
                            .textInputAutocapitalization(.never)
                        #endif
                        VStack(alignment: .leading, spacing: 6) {
                            Text("Voice name", bundle: .module).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                                .accessibilityHidden(true)
                            TextField(text: $voice) { Text("Voice name", bundle: .module) }
                                .textFieldStyle(WellTextFieldStyle()).autocorrectionDisabled()
                        }
                        HStack {
                            Button { dismiss() } label: { Text("Cancel", bundle: .module) }
                                .buttonStyle(.kodosi(.secondary, size: .small))
                            Spacer()
                            Button { save(true) } label: { Text("Check and enable", bundle: .module) }
                                .buttonStyle(.kodosi(.primary, size: .small))
                                .disabled(requiresKey && key.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                                .accessibilityIdentifier("speech.save")
                        }
                    } else {
                        HStack {
                            if speech.enabled {
                                Button { edit() } label: { Text("Voice and key", bundle: .module) }
                                    .buttonStyle(.kodosi(.secondary, size: .small))
                            }
                            Spacer()
                            Button { save(false, remove: true) } label: { Text("Remove API key", bundle: .module) }
                                .buttonStyle(.kodosi(.secondary, size: .small))
                        }
                    }
                }
                .padding(14)
            }
            if saving.running { ProgressView().padding(10) }
            if let problem = saving.failure {
                Text(verbatim: problem).foregroundStyle(theme.colors.caution).appTextStyle(.footnote).padding(14)
            }
        }
        .disabled(saving.running)
        .onChange(of: speech.revision) { dismiss() }
        .onDisappear { dismiss() }
    }

    private var requiresKey: Bool { !speech.configured || region != speech.region }

    private func edit() {
        region = speech.region
        voice = speech.voice
        saving.failure = nil
        editing = true
    }

    private func dismiss() {
        editing = false
        key = ""
        saving.failure = nil
    }

    private func save(_ enabled: Bool, remove: Bool = false) {
        saving.run {
            try await account.save(enabled: enabled, key: enabled ? key : "", region: enabled ? region : speech.region,
                                   voice: enabled ? voice : speech.voice, remove: remove)
            dismiss()
        }
    }
}
