import AppKit
import KodosiBridge
import KodosiDesign
import SwiftUI

struct BrowserSettingsView: View {
    private static let clearKey = "clear"
    private static let engineKey = "engine"
    private static let privacyKey = "privacy"

    private struct Privacy: Equatable {
        var formPredictions: Bool
        var crossSiteCookies: Bool
        var adblock: Bool
        var excludedHosts: [String]
    }

    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var status: BrowserStatus?
    @State private var revision = 0
    @State private var working: String?
    @State private var done: [String: String] = [:]
    @State private var problem: String?
    @State private var clearing = false
    @State private var chosen: Privacy?

    var body: some View {
        VStack(alignment: .leading, spacing: 22) {
            ListGroup {
                ListRow(String(localized: "Kodosi Browser"), subtitle: engineLine, symbol: .browserA, tint: TileTint.blue) {
                    if let status, status.getting == nil {
                        step(status.engine == nil ? String(localized: "Download") : String(localized: "Check for Updates"),
                             key: Self.engineKey, identifier: "settings.browser.get")
                        {
                            try await deps.canvas.getBrowser()
                            let fresh = try await deps.canvas.browserStatus()
                            if status.engine != nil, status.engine == fresh.engine {
                                done[Self.engineKey] = String(localized: "Up to date")
                            }
                        }
                    }
                }
            }
            ListGroup(footer: "Applies right away without restarting the browser.") {
                privacyChoice("Block ads and trackers", "Uses EasyList and EasyPrivacy filter lists",
                              symbol: .shield, tint: TileTint.teal, isOn: privacy(\.adblock))
                    .accessibilityIdentifier("settings.browser.adblock")
            }
            if let excluded = privacyChoices?.excludedHosts, !excluded.isEmpty {
                ListGroup(title: "Excluded sites") {
                    ForEach(excluded, id: \.self) { host in
                        ListRow(host, symbol: .shieldOff, tint: TileTint.amber) {
                            let token = AccessibilityIdentifier.token(host)
                            Button("Remove") { removeExcludedHost(host) }
                                .buttonStyle(.kodosi(.secondary, size: .small))
                                .disabled(working != nil)
                                .accessibilityIdentifier("settings.browser.excluded.\(token)")
                        }
                    }
                }
            }
            ListGroup(footer: "Changing these restarts Kodosi Browser and reloads its pages.") {
                privacyChoice("Form predictions from Google", "Sends Google a code for each form to help fill it in",
                              symbol: .form, tint: TileTint.green, isOn: privacy(\.formPredictions))
                    .accessibilityIdentifier("settings.browser.formPredictions")
                privacyChoice("Cross-site cookies", "Sites inside a page, like a YouTube video, recognize you",
                              symbol: .eye, tint: TileTint.purple, isOn: privacy(\.crossSiteCookies))
                    .accessibilityIdentifier("settings.browser.crossSiteCookies")
            }
            ListGroup(footer: "Agents in your private sessions on this computer can use copied sign-ins. Passkeys stay in your browser.") {
                if let status, status.sources.isEmpty {
                    ListRow(String(localized: "No other browser on this Mac"), symbol: .web, tint: TileTint.graphite)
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
                            CopySignIns(source: source.name, copying: working == source.name) { scope in
                                run(source.name) {
                                    let sites = try await deps.canvas.copySignIns(from: source.name, scope: scope)
                                    done[source.name] = String(localized: "Copied for \(sites) sites")
                                }
                            }
                            .disabled(working != nil)
                            .accessibilityIdentifier("settings.browser.copy.\(token)")
                        }
                    }
                }
            }
            ListGroup {
                ListRow(String(localized: "Copied sign-ins"), subtitle: copiedLine, symbol: .key, tint: TileTint.amber) {
                    step(String(localized: "Remove"), key: "forget", identifier: "settings.browser.forget", disabled: (status?.sites ?? 0) == 0) {
                        _ = try await deps.canvas.removeCopiedSignIns()
                        done = [:]
                    }
                }
                ListRow(String(localized: "Browsing data"),
                        subtitle: done[Self.clearKey] ?? String(localized: "Sign-ins and site data of your private sessions"),
                        symbol: .trash, tint: TileTint.red)
                {
                    Button("Remove All…") { clearing = true }
                        .buttonStyle(.kodosi(.secondary, size: .small))
                        .disabled(working != nil)
                        .accessibilityIdentifier("settings.browser.clear")
                }
            }
            if let problem {
                ErrorNote(message: problem).transition(AnyTransition.rise)
            }
        }
        .animation(theme.motion.spring, value: problem)
        .animation(theme.motion.spring, value: status)
        .confirmationDialog("Remove all browsing data?", isPresented: $clearing, titleVisibility: .visible) {
            Button("Remove All", role: .destructive) { clear() }
        } message: { Text("Sites forget you in your private sessions on this Mac, and open pages reload.") }
        .task(id: deps.accountEpoch) { await load() }
        .task(id: getting) {
            while getting {
                try? await Task.sleep(for: .milliseconds(400))
                let requested = revision
                let fresh = try? await deps.canvas.browserStatus()
                guard !Task.isCancelled else { return }
                if let fresh, requested == revision {
                    status = fresh
                }
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            if working == nil {
                Task { await load() }
            }
        }
    }

    private var getting: Bool {
        working == Self.engineKey || status?.getting != nil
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

    private var privacyChoices: Privacy? {
        chosen ?? status.map {
            Privacy(formPredictions: $0.formPredictions, crossSiteCookies: $0.crossSiteCookies,
                    adblock: $0.adblock, excludedHosts: $0.excludedHosts)
        }
    }

    private func privacy(_ choice: WritableKeyPath<Privacy, Bool>) -> Binding<Bool> {
        Binding {
            privacyChoices?[keyPath: choice] ?? false
        } set: { on in
            guard var changed = privacyChoices else { return }
            changed[keyPath: choice] = on
            savePrivacy(changed)
        }
    }

    private func removeExcludedHost(_ host: String) {
        guard var changed = privacyChoices else { return }
        changed.excludedHosts.removeAll { $0 == host }
        savePrivacy(changed)
    }

    private func savePrivacy(_ changed: Privacy) {
        chosen = changed
        run(Self.privacyKey) {
            try await deps.canvas.setBrowserPrivacy(
                formPredictions: changed.formPredictions,
                crossSiteCookies: changed.crossSiteCookies,
                adblock: changed.adblock,
                excludedHosts: changed.excludedHosts,
            )
        }
    }

    private func privacyChoice(_ title: LocalizedStringKey, _ subtitle: LocalizedStringKey, symbol: KodosiIcon, tint: Color,
                               isOn: Binding<Bool>) -> some View
    {
        Toggle(isOn: isOn) {
            HStack(spacing: 12) {
                IconTile(symbol: symbol, tint: tint, size: 28)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                    Text(subtitle).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                }
            }
        }
        .padding(.horizontal, 14).frame(minHeight: 52)
        .disabled(privacyChoices == nil || working != nil)
    }

    private func step(_ title: String, key: String, identifier: String, disabled: Bool = false,
                      _ action: @escaping @MainActor () async throws -> Void) -> some View
    {
        Button {
            run(key, action)
        } label: {
            Text(title).opacity(working == key ? 0 : 1)
                .overlay {
                    if working == key {
                        Spinner(size: 12)
                    }
                }
        }
        .buttonStyle(.kodosi(.secondary, size: .small))
        .disabled(working != nil || disabled)
        .accessibilityIdentifier(identifier)
    }

    private func clear() {
        run(Self.clearKey) {
            try await deps.canvas.removeBrowsingData()
            done = [Self.clearKey: String(localized: "Removed")]
        }
    }

    private func load() async {
        revision += 1
        let requested = revision
        do {
            let fresh = try await deps.canvas.browserStatus()
            guard !Task.isCancelled, requested == revision else { return }
            status = fresh
            chosen = nil
        } catch {
            guard !Task.isCancelled, requested == revision else { return }
            problem = error.localizedDescription
        }
    }

    private func run(_ key: String, _ action: @escaping @MainActor () async throws -> Void) {
        revision += 1
        working = key
        problem = nil
        done[key] = nil
        Task {
            do {
                try await action()
            } catch {
                problem = error.localizedDescription
            }
            await load()
            working = nil
        }
    }
}

private struct CopySignIns: View {
    let source: String
    let copying: Bool
    let copy: (CanvasStore.SignInScope) -> Void
    @State private var showing = false
    @State private var domain = ""
    @State private var allSites = false

    var body: some View {
        Button {
            domain = ""
            allSites = false
            showing = true
        } label: {
            Text("Copy…").opacity(copying ? 0 : 1)
                .overlay {
                    if copying {
                        Spinner(size: 12)
                    }
                }
        }
        .buttonStyle(.kodosi(.secondary, size: .small))
        .popover(isPresented: $showing) {
            VStack(alignment: .leading, spacing: 12) {
                Text("Copy sign-ins").fontWeight(.semibold)
                Text(source).appTextStyle(.footnote)
                TextField("Exact domain (example.com)", text: $domain)
                    .textFieldStyle(.plain).padding(10).well(Radius.md)
                    .disabled(allSites)
                    .accessibilityIdentifier("settings.browser.domain")
                Text("Copying just mail.example.com excludes sign-ins for example.com.")
                    .appTextStyle(.footnote)
                    .fixedSize(horizontal: false, vertical: true)
                Toggle("All sites", isOn: $allSites)
                    .toggleStyle(.checkbox)
                    .accessibilityIdentifier("settings.browser.allSites")
                Text("Agents in your private sessions on this computer can use copied sign-ins. Passkeys stay in your browser.").appTextStyle(.footnote).fixedSize(horizontal: false, vertical: true)
                HStack {
                    Spacer()
                    Button("Cancel") { showing = false }
                        .buttonStyle(.kodosi(.secondary))
                        .keyboardShortcut(.cancelAction)
                    Button(allSites ? String(localized: "Copy all sites") : String(localized: "Copy")) {
                        showing = false
                        copy(allSites ? .all : .site(domain))
                    }
                    .buttonStyle(.kodosi(.primary))
                    .disabled(!allSites && domain.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .keyboardShortcut(.defaultAction)
                    .accessibilityIdentifier("settings.browser.confirmCopy")
                }
            }
            .frame(width: 300)
            .padding(16)
        }
    }
}

private struct BrowserIcon: View {
    private static let apps = [
        "chrome": "com.google.Chrome", "edge": "com.microsoft.edgemac", "brave": "com.brave.Browser",
        "chromium": "org.chromium.Chromium", "arc": "company.thebrowser.Browser", "vivaldi": "com.vivaldi.Vivaldi",
        "firefox": "org.mozilla.firefox", "safari": "com.apple.Safari",
    ]
    private static var icons: [String: NSImage] = [:]

    let browser: String

    var body: some View {
        if let icon = Self.icon(of: browser) {
            Image(nsImage: icon).resizable().interpolation(.high).frame(width: 28, height: 28)
                .accessibilityHidden(true)
        } else {
            IconTile(symbol: .web, tint: TileTint.teal, size: 28)
        }
    }

    private static func icon(of browser: String) -> NSImage? {
        if let icon = icons[browser] {
            return icon
        }
        guard let identifier = apps[browser],
              let app = NSWorkspace.shared.urlForApplication(withBundleIdentifier: identifier) else { return nil }
        let icon = NSWorkspace.shared.icon(forFile: app.path(percentEncoded: false))
        icons[browser] = icon
        return icon
    }
}
