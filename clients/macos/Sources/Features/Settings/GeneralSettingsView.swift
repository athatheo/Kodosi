import KodosiBridge
import KodosiDesign
import SwiftUI

struct GeneralSettingsView: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme

    private var version: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""
    }

    private var updatesFooter: LocalizedStringKey {
        if !deps.updater.configured {
            return "This build of Kodosi does not update itself."
        }
        return deps.updater.automatic
            ? "Kodosi installs updates while nobody is using it."
            : "Kodosi asks before it downloads an update."
    }

    private var closeFooter: LocalizedStringKey {
        deps.settings.keepRunning
            ? "Your sessions keep running, and Kodosi stays in the menu bar."
            : "Closing the window quits Kodosi and stops your sessions until it opens again."
    }

    private var canvasFooter: LocalizedStringKey {
        deps.settings.opensCanvas
            ? "The canvas opens when an agent shows or changes something on it, unless you closed it."
            : "You open the canvas yourself. Its keys show what is new."
    }

    private var languageFooter: LocalizedStringKey {
        let next = deps.settings.nextLanguage
        guard next != AppLanguage.current else {
            return "Kodosi uses the language of macOS unless you choose another."
        }
        return "Quit and reopen Kodosi to switch to \(AppLanguage.name(of: next))."
    }

    private var commandFooter: LocalizedStringKey {
        guard let link = deps.commandLink else {
            return "Agents in Kodosi terminals can always use the kodosi command."
        }
        if deps.launcher.catalog != nil, deps.launcher.catalog?.kodosi == nil {
            return "To use kodosi in other terminals, add \((link as NSString).deletingLastPathComponent) to your PATH."
        }
        return "Agents can use the kodosi command in any terminal."
    }

    var body: some View {
        @Bindable var updater = deps.updater
        @Bindable var settings = deps.settings
        VStack(alignment: .leading, spacing: 22) {
            ListGroup(footer: updatesFooter) {
                ListRow(String(localized: "Version"), subtitle: version, symbol: .about, tint: TileTint.blue) {
                    Button(updater.actionTitle) { updater.restart() }
                        .disabled(!updater.canAct)
                        .accessibilityIdentifier("settings.updates.check")
                }
                Toggle(isOn: $updater.automatic) {
                    HStack(spacing: 12) {
                        IconTile(symbol: .download, tint: TileTint.green, size: 28)
                        Text("Update automatically")
                    }
                }
                .padding(.horizontal, 14).frame(minHeight: 52)
                .disabled(!updater.canAct)
                .accessibilityIdentifier("settings.updates.automatic")
            }
            ListGroup {
                AboutLinks()
            }
            ListGroup(footer: languageFooter, footerColor: settings.nextLanguage != AppLanguage.current ? theme.colors.caution : nil) {
                ListRow(String(localized: "Language"), symbol: .language, tint: TileTint.teal) {
                    MenuPicker(
                        title: "Language",
                        selection: $settings.language,
                        values: [nil] + AppLanguage.choices.map(\.tag),
                        label: { tag in tag.map(AppLanguage.name(of:)) ?? String(localized: "Same as macOS") },
                        identifier: "settings.language",
                    )
                }
            }
            if deps.account.isReady {
                SpeechSettings().id(deps.accountEpoch)
            }
            ListGroup(footer: closeFooter) {
                Toggle(isOn: Binding(get: { settings.keepRunning }, set: { keeps in
                    settings.keepRunning = keeps
                    settings.keepRunningChosen = true
                })) {
                    HStack(spacing: 12) {
                        IconTile(symbol: .window, tint: TileTint.blue, size: 28)
                        Text("Keep running when the window closes")
                    }
                }
                .padding(.horizontal, 14).frame(minHeight: 52)
                .accessibilityIdentifier("settings.keepRunning")
            }
            ListGroup {
                Toggle(isOn: Binding(get: { deps.workbench.groupUnreads }, set: {
                    deps.workbench.setGroupUnreads($0, sessions: deps.sessions)
                })) {
                    HStack(spacing: 12) {
                        IconTile(symbol: .sidebar, tint: TileTint.blue, size: 28)
                        Text("Group unread sessions below Projects")
                    }
                }
                .padding(.horizontal, 14).frame(minHeight: 52)
                .accessibilityIdentifier("settings.groupUnreads")
            }
            ListGroup(footer: canvasFooter) {
                Toggle(isOn: $settings.opensCanvas) {
                    HStack(spacing: 12) {
                        IconTile(symbol: .canvas, tint: TileTint.orange, size: 28)
                        Text("Open the canvas by itself")
                    }
                }
                .padding(.horizontal, 14).frame(minHeight: 52)
                .accessibilityIdentifier("settings.opensCanvas")
            }
            ListGroup(footer: commandFooter) {
                ListRow(String(localized: "Command line"),
                        subtitle: deps.commandLink ?? String(localized: "Only in Kodosi terminals"),
                        monoSubtitle: deps.commandLink != nil, symbol: .prompt, tint: TileTint.graphite)
            }
            PermissionsGroup()
        }
    }
}
