import AppKit
import KodosiBridge
import KodosiDesign
import SwiftUI

struct BrowserSettingsView: View {
    private static let clearKey = "clear"
    private static let engineKey = "engine"
    private static let privacyKey = "privacy"

    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @AppStorage(BrowserHistory.storageKey) private var history = BrowserHistory()
    @State private var status: BrowserStatus?
    /// Counts the questions about the browser's state. Only the answer to the last one counts.
    @State private var asked = 0
    @State private var attempt = Attempt()
    @State private var done: [String: String] = [:]
    @State private var clearing = false
    @State private var chosen: BrowserPrivacy?

    var body: some View {
        VStack(alignment: .leading, spacing: 22) {
            engine
            ListGroup(footer: "Applies right away without restarting the browser.") {
                privacyChoice(String(localized: "Block ads and trackers"), String(localized: "Uses EasyList and EasyPrivacy filter lists"),
                              symbol: .shieldCheck, tint: TileTint.green, isOn: privacy(\.adblock))
                    .accessibilityIdentifier("settings.browser.adblock")
            }
            excludedSites
            ListGroup(footer: "Changing these restarts Kodosi Browser and reloads its pages.") {
                privacyChoice(String(localized: "Form predictions from Google"),
                              String(localized: "Sends Google a code for each form to help fill it in"), symbol: .wand, tint: TileTint.purple, isOn: privacy(\.formPredictions))
                    .accessibilityIdentifier("settings.browser.formPredictions")
                privacyChoice(String(localized: "Cross-site cookies"),
                              String(localized: "Sites inside a page, like a YouTube video, recognize you"), symbol: .web, tint: TileTint.blue, isOn: privacy(\.crossSiteCookies))
                    .accessibilityIdentifier("settings.browser.crossSiteCookies")
            }
            otherBrowsers
            kept
            if let failure = attempt.failure {
                ErrorNote(message: failure).transition(AnyTransition.rise)
            }
        }
        .animation(theme.motion.spring, value: attempt.failure)
        .animation(theme.motion.spring, value: status)
        .confirmationDialog("Remove all browsing data?", isPresented: $clearing, titleVisibility: .visible) {
            Button("Remove All", role: .destructive) { clear() }
        } message: { Text("This signs you out of sites in private sessions on this Mac. Open pages reload.") }
        .task { await look() }
        .task(id: getting) {
            while getting {
                try? await Task.sleep(for: .milliseconds(400))
                if !Task.isCancelled { try? await load() }
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            if !attempt.running {
                Task { await look() }
            }
        }
    }

    /// The browser that Kodosi brings, with its version.
    private var engine: some View {
        ListGroup {
            ListRow(String(localized: "Kodosi Browser"), subtitle: engineLine, symbol: .browserA, tint: TileTint.graphite) {
                if let status, status.getting == nil {
                    step(status.engine == nil ? String(localized: "Download") : String(localized: "Check for Updates"),
                         key: Self.engineKey, identifier: "settings.browser.get")
                    {
                        try await deps.commands.getBrowser()
                        let fresh = try await deps.commands.browserStatus()
                        if status.engine != nil, status.engine == fresh.engine {
                            done[Self.engineKey] = String(localized: "Up to date")
                        }
                    }
                }
            }
        }
    }

    /// The sites where ads and trackers stay.
    @ContentBuilder private var excludedSites: some View {
        if let excluded = shownPrivacy?.excludedHosts, !excluded.isEmpty {
            ListGroup(title: "Excluded sites") {
                ForEach(excluded, id: \.self) { host in
                    ListRow(host, symbol: .web, tint: TileTint.teal) {
                        let token = AccessibilityIdentifier.token(host)
                        Button("Remove") { changePrivacy { $0.excludedHosts.removeAll { $0 == host } } }
                            .buttonStyle(.kodosi(.secondary, size: .small))
                            .disabled(attempt.running)
                            .accessibilityIdentifier("settings.browser.excluded.\(token)")
                    }
                }
            }
        }
    }

    /// Whose sign-ins can be copied.
    private var otherBrowsers: some View {
        ListGroup(title: "Copy sign-ins",
                  footer: "Agents in your private sessions on this computer can use copied sign-ins. Passkeys stay in your browser.")
        {
            if let status, status.sources.isEmpty {
                ListRow(String(localized: "No other browser on this Mac"))
            }
            ForEach(status?.sources ?? [], id: \.self) { source in
                ListRow(title: source.name,
                        subtitle: source.protected ? String(localized: "Needs Full Disk Access") : done[source.name])
                {
                    BrowserIcon(browser: source.browser)
                } trailing: {
                    let token = AccessibilityIdentifier.token(source.name)
                    if source.protected {
                        Button("Allow…") { PrivacyGuide.shared.show(.fullDiskAccess, theme: theme) }
                            .buttonStyle(.kodosi(.secondary, size: .small))
                            .accessibilityIdentifier("settings.browser.allow.\(token)")
                    } else {
                        CopySignIns(source: source.name, copying: attempt.subject == source.name) { scope in
                            run(source.name) {
                                let sites = try await deps.commands.copySignIns(from: source.name, scope: scope)
                                done[source.name] = String(localized: "Copied for \(sites) sites")
                            }
                        }
                        .disabled(attempt.running)
                        .accessibilityIdentifier("settings.browser.copy.\(token)")
                    }
                }
            }
        }
    }

    /// What the browser keeps, and the way to remove it.
    private var kept: some View {
        ListGroup {
            ListRow(String(localized: "Copied sign-ins"), subtitle: copiedLine, symbol: .key, tint: TileTint.amber) {
                step(String(localized: "Remove"), key: "forget", identifier: "settings.browser.forget", disabled: (status?.sites ?? 0) == 0) {
                    _ = try await deps.commands.removeCopiedSignIns()
                    done = [:]
                }
            }
            ListRow(String(localized: "Browsing data"),
                    subtitle: done[Self.clearKey] ?? String(localized: "Sign-ins and site data of your private sessions"), symbol: .trash, tint: TileTint.red)
            {
                Button("Remove All…") { clearing = true }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .disabled(attempt.running)
                    .accessibilityIdentifier("settings.browser.clear")
            }
        }
    }

    private var getting: Bool {
        attempt.subject == Self.engineKey || status?.getting != nil
    }

    private var engineLine: String {
        guard let status else { return String(localized: "Looking on this Mac") }
        if let getting = status.getting {
            return String(localized: "Downloading, \(getting)%")
        }
        guard let engine = status.engine else { return String(localized: "Downloads when the shared browser first opens") }
        return done[Self.engineKey].map { "\(engine) · \($0)" } ?? engine
    }

    private var copiedLine: String {
        guard let sites = status?.sites, sites > 0 else { return String(localized: "None") }
        return String(localized: "For \(sites) sites")
    }

    private var shownPrivacy: BrowserPrivacy? {
        chosen ?? status?.privacy
    }

    private func privacy(_ choice: WritableKeyPath<BrowserPrivacy, Bool>) -> Binding<Bool> {
        Binding { shownPrivacy?[keyPath: choice] ?? false } set: { on in changePrivacy { $0[keyPath: choice] = on } }
    }

    private func changePrivacy(_ change: (inout BrowserPrivacy) -> Void) {
        guard !attempt.running, var changed = shownPrivacy else { return }
        change(&changed)
        chosen = changed
        run(Self.privacyKey) { [changed] in try await deps.commands.setBrowserPrivacy(changed) }
    }

    private func privacyChoice(_ title: String, _ subtitle: String, symbol: KodosiIcon, tint: Color, isOn: Binding<Bool>) -> some View {
        SwitchRow(title, subtitle: subtitle, symbol: symbol, tint: tint, isOn: isOn).disabled(shownPrivacy == nil || attempt.running)
    }

    private func step(_ title: String, key: String, identifier: String, disabled: Bool = false,
                      _ action: @escaping @MainActor () async throws -> Void) -> some View
    {
        Button {
            run(key, action)
        } label: {
            BusyLabel(title: title, busy: attempt.subject == key)
        }
        .buttonStyle(.kodosi(.secondary, size: .small))
        .disabled(attempt.running || disabled)
        .accessibilityIdentifier(identifier)
    }

    private func clear() {
        let epoch = deps.accountEpoch
        run(Self.clearKey) {
            guard epoch == deps.accountEpoch else { return }
            let account = deps.account.userId
            try await deps.commands.removeBrowsingData()
            history.removeLocal(account: account)
            done = [Self.clearKey: String(localized: "Removed")]
        }
    }

    private func load() async throws {
        asked += 1
        let mine = asked
        let fresh = try await deps.commands.browserStatus()
        guard !Task.isCancelled, mine == asked else { return }
        status = fresh
        chosen = nil
    }

    private func look() async {
        do { try await load() } catch {
            if !Task.isCancelled { attempt.failure = error.localizedDescription }
        }
    }

    private func run(_ key: String, _ action: @escaping @MainActor () async throws -> Void) {
        done[key] = nil
        attempt.run(key) {
            do { try await action() } catch {
                try? await load()
                throw error
            }
            try await load()
        }
    }
}
