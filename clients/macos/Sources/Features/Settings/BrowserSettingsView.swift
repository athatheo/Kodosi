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
    }

    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var status: BrowserStatus?
    @State private var working: String?
    @State private var done: [String: String] = [:]
    @State private var problem: String?
    @State private var clearing = false
    @State private var chosen: Privacy?

    var body: some View {
        VStack(alignment: .leading, spacing: 22) {
            ListGroup {
                ListRow(String(localized: "Kodosi Browser"), subtitle: engineLine, symbol: "globe", tint: TileTint.blue) {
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
            ListGroup(footer: "Kodosi Browser starts again when you change one of these, and its open pages load again.") {
                privacyChoice("Form predictions from Google", "Sends Google a code of each form to learn what its fields are for",
                              symbol: "list.bullet.rectangle", tint: TileTint.green, isOn: privacy(\.formPredictions))
                    .accessibilityIdentifier("settings.browser.formPredictions")
                privacyChoice("Cross-site cookies", "Sites shown inside a page, such as YouTube or Google, know you there",
                              symbol: "eye", tint: TileTint.purple, isOn: privacy(\.crossSiteCookies))
                    .accessibilityIdentifier("settings.browser.crossSiteCookies")
            }
            ListGroup(footer: "Sites then know you in your private sessions on this Mac. Passkeys and sign-ins bound to a device stay in their own browser.") {
                if let status, status.sources.isEmpty {
                    ListRow(String(localized: "No other browser on this Mac"), symbol: "globe", tint: TileTint.graphite)
                }
                ForEach(status?.sources ?? [], id: \.self) { source in
                    ListRow(title: source.name,
                            subtitle: done[source.name] ?? (source.protected ? String(localized: "Needs Full Disk Access") : nil))
                    {
                        BrowserIcon(browser: source.browser)
                    } trailing: {
                        let token = AccessibilityIdentifier.token(source.name)
                        if source.protected {
                            Button("Allow…") { PrivacyGuide.shared.show(.fullDiskAccess, theme: theme) }
                                .buttonStyle(.kodosi(.secondary, size: .small))
                                .accessibilityIdentifier("settings.browser.allow.\(token)")
                        } else {
                            step(String(localized: "Copy"), key: source.name, identifier: "settings.browser.copy.\(token)") {
                                let sites = try await deps.canvas.copySignIns(from: source.name)
                                done[source.name] = String(localized: "Copied for \(sites) sites")
                            }
                        }
                    }
                }
            }
            ListGroup {
                ListRow(String(localized: "Copied sign-ins"), subtitle: copiedLine, symbol: "key.fill", tint: TileTint.amber) {
                    step(String(localized: "Remove"), key: "forget", identifier: "settings.browser.forget", disabled: (status?.sites ?? 0) == 0) {
                        _ = try await deps.canvas.removeCopiedSignIns()
                        done = [:]
                    }
                }
                ListRow(String(localized: "Browsing data"),
                        subtitle: done[Self.clearKey] ?? String(localized: "Sign-ins and site data of your private sessions"),
                        symbol: "trash.fill", tint: TileTint.red)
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
        } message: { Text("Sites forget you in your private sessions on this Mac. Their open pages load again.") }
        .task(id: deps.accountEpoch) { await load() }
        .task(id: getting) {
            while getting {
                try? await Task.sleep(for: .milliseconds(400))
                let fresh = try? await deps.canvas.browserStatus()
                guard !Task.isCancelled else { return }
                if let fresh {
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
        chosen ?? status.map { Privacy(formPredictions: $0.formPredictions, crossSiteCookies: $0.crossSiteCookies) }
    }

    private func privacy(_ choice: WritableKeyPath<Privacy, Bool>) -> Binding<Bool> {
        Binding {
            privacyChoices?[keyPath: choice] ?? false
        } set: { on in
            guard var changed = privacyChoices else { return }
            changed[keyPath: choice] = on
            chosen = changed
            run(Self.privacyKey) {
                try await deps.canvas.setBrowserPrivacy(formPredictions: changed.formPredictions,
                                                        crossSiteCookies: changed.crossSiteCookies)
            }
        }
    }

    private func privacyChoice(_ title: LocalizedStringKey, _ subtitle: LocalizedStringKey, symbol: String, tint: Color,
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
        do {
            status = try await deps.canvas.browserStatus()
            chosen = nil
        } catch {
            problem = error.localizedDescription
        }
    }

    private func run(_ key: String, _ action: @escaping @MainActor () async throws -> Void) {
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
            IconTile(symbol: "globe", tint: TileTint.teal, size: 28)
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
