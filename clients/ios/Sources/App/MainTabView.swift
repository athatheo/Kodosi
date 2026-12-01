import KodosiBridge
import KodosiDesign
import SwiftUI
import UIKit

/// A place of the app with pages of its own.
enum MainTab: Hashable {
    case sessions, projects, dosi, machines, settings

    var title: String {
        switch self {
        case .sessions: String(localized: "Sessions")
        case .projects: String(localized: "Projects")
        case .dosi: String(localized: "Dosi")
        case .machines: String(localized: "My machines")
        case .settings: String(localized: "Settings")
        }
    }

    var symbol: KodosiIcon {
        switch self {
        case .sessions: .sessions
        case .projects: .projects
        case .dosi: .dosi
        case .machines: .machines
        case .settings: .settings
        }
    }

    /// The key of the place in the bar of a narrow screen.
    var barKey: KodosiIcon {
        switch self {
        case .sessions: .placeSessions
        case .projects: .placeProjects
        case .dosi: .placeDosi
        case .machines: .placeMachines
        case .settings: .placeSettings
        }
    }
}

/// A key of the bar: a place, My notes, or on a narrow screen the key whose page lists what has no key.
private enum BarKey: Hashable {
    case place(MainTab)
    case notes
    case more
}

struct MainTabView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.wideLayout) private var wide
    @AppStorage(BarLayout.storageKey) private var layout = BarLayout()
    @State private var key = BarKey.place(.sessions)
    @State private var sessions = NavigationPath()
    @State private var projects = NavigationPath()
    @State private var dosi = NavigationPath()
    @State private var machines = NavigationPath()
    @State private var settings = NavigationPath()
    @State private var more = NavigationPath()

    /// A narrow bar has room for five keys. A wide screen shows each place.
    private var narrow: Bool {
        !wide
    }

    private var keys: [BarKey] {
        guard narrow else {
            return [.sessions, .projects, .dosi, .machines, .settings].map(BarKey.place)
        }
        return [.place(.sessions)] + layout.keyed.map { $0.place.map(BarKey.place) ?? .notes } + [last]
    }

    /// The last key of a narrow bar. Its page lists what has no key, and the places that it lists open over it.
    private var last: BarKey {
        layout.endsWithSettings ? .place(.settings) : .more
    }

    var body: some View {
        TabView(selection: chosen) {
            ForEach(keys, id: \.self) { key in
                tab(key)
            }
        }
        .tabViewStyle(.sidebarAdaptable)
        .tabBarMinimizeBehavior(.onScrollDown)
        .tint(theme.colors.accentStrong)
        .myNotes(sheet: !narrow || !layout.keyed.contains(.notes))
        // My notes go down by themselves after a copy, or on Escape. As a place of the bar they then
        // give way to Sessions, where a copied prompt is going.
        .onChange(of: model.notes.raised) { _, raised in
            if !raised, key == .notes {
                show(.terminals)
            }
        }
        .onChange(of: narrow) { _, _ in settle() }
        .onChange(of: layout) { _, _ in settle() }
        .onChange(of: model.sessions.entries, initial: true) { _, sessions in model.push.remember(sessions) }
        .task(id: model.push.opened) {
            guard let opened = model.push.opened else { return }
            let target = await model.sessions.notificationTarget(opened)
            guard !Task.isCancelled else { return }
            model.push.opened = nil
            PresentedScreens.close()
            show(.sessions, pages: target.map { [SessionRoute(sessionId: $0.id)] } ?? [])
        }
        .onChange(of: model.openedInvite != nil, initial: true) { _, opened in
            guard opened else { return }
            show(.settings, pages: [PeopleRoute()])
        }
    }

    /// A second touch of the last key goes back to its first page.
    private var chosen: Binding<BarKey> {
        Binding(
            get: { key },
            set: { next in
                if narrow, next == key, next == last {
                    held.wrappedValue = NavigationPath()
                }
                key = next
            },
        )
    }

    @TabContentBuilder<BarKey>
    private func tab(_ key: BarKey) -> some TabContent<BarKey> {
        let selected = key == self.key
        switch key {
        case let .place(place):
            Tab(value: key) {
                stack(key, path(place)) { home(place) }
            } label: {
                mark(place.title, narrow ? place.barKey : selected ? place.symbol.fill : place.symbol)
            }
            .badge(model.calls(place) + (narrow && key == last ? restCalls : 0))
            .accessibilityLabel(Text(verbatim: place.title))
            .accessibilityIdentifier("tab.\(place)")
        case .notes:
            Tab(value: key) {
                NotesPlace()
            } label: {
                mark(BarPlace.notes.title, narrow ? BarPlace.notes.barKey : selected ? BarPlace.notes.symbol.fill : BarPlace.notes.symbol)
            }
            .accessibilityLabel(Text(verbatim: BarPlace.notes.title))
            .accessibilityIdentifier("tab.notes")
        case .more:
            Tab(value: key) {
                stack(key, $more) { MoreHome() }
            } label: {
                mark(String(localized: "More"), .placeMore)
            }
            .badge(model.calls(.settings) + restCalls)
            .accessibilityLabel(Text("More"))
            .accessibilityIdentifier("tab.more")
        }
    }

    /// A narrow bar shows the icon alone, and the tab says the name to VoiceOver. A wide screen has
    /// room for the name.
    @ContentBuilder
    private func mark(_ title: String, _ symbol: KodosiIcon) -> some View {
        if narrow {
            Image(icon: symbol)
        } else {
            Label(title, icon: symbol)
        }
    }

    /// The pages of a key. A place with no key opens over the first page of the last key, as a page of its own.
    private func stack(_ key: BarKey, _ path: Binding<NavigationPath>, @ContentBuilder first: () -> some View) -> some View {
        NavigationStack(path: path) {
            first().navigationDestination(for: MainTab.self) { home($0) }
        }
        .environment(\.openRoute, OpenRouteAction(in: key) { path.wrappedValue.append($0) })
        .tint(theme.colors.ink)
    }

    @ContentBuilder
    private func home(_ place: MainTab) -> some View {
        switch place {
        case .sessions: SessionsHome()
        case .projects: ProjectsHome()
        case .dosi: DosiHome { show($0) }
        case .machines: MachinesHome()
        case .settings: SettingsHome()
        }
    }

    private func path(_ place: MainTab) -> Binding<NavigationPath> {
        switch place {
        case .sessions: $sessions
        case .projects: $projects
        case .dosi: $dosi
        case .machines: $machines
        case .settings: $settings
        }
    }

    /// The pages of the last key of a narrow bar.
    private var held: Binding<NavigationPath> {
        layout.endsWithSettings ? $settings : $more
    }

    private func keyed(_ place: MainTab) -> Bool {
        keys.contains(.place(place))
    }

    /// The count of what waits in the places that the last key of a narrow bar lists.
    private var restCalls: Int {
        layout.rest.compactMap(\.place).reduce(0) { $0 + model.calls($1) }
    }

    /// After the screen's width or the bar's keys change, the place in view keeps its key, or becomes a page of
    /// the last key. The pages that were open over it do not go with it.
    private func settle() {
        switch key {
        case let .place(place):
            show(place)
        case .more, .notes:
            if !keys.contains(key) {
                show(.settings)
            }
        }
    }

    /// Brings a place into view: by its own key, or as a page of a narrow bar's last key.
    private func show(_ place: MainTab) {
        if keyed(place) {
            key = .place(place)
        } else {
            key = last
            held.wrappedValue = NavigationPath([place])
        }
    }

    /// Brings a place into view with these pages open over its first page.
    private func show(_ place: MainTab, pages: [some Hashable]) {
        show(place)
        if keyed(place) {
            path(place).wrappedValue = NavigationPath(pages)
        } else {
            pages.forEach { held.wrappedValue.append($0) }
        }
    }
}

extension AppModel {
    /// How many things wait for the person in a place.
    func calls(_ place: MainTab) -> Int {
        switch place {
        case .sessions:
            return sessions.needsYou.count
        case .projects:
            return projects.invitations.count + projects.entries.count(where: \.unread)
        case .dosi:
            let questions = dosi.openQuestions.count
            return questions > 0 ? questions : dosi.unseen ? 1 : 0
        case .machines:
            return 0
        case .settings:
            return people.incoming.count + account.deviceRequests.count + (account.otherDeviceReset == nil ? 0 : 1)
        }
    }
}

private enum PresentedScreens {
    /// Restrict dismissal to `.normal` windows so the app lock cover window stays intact.
    static func close() {
        let windows = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows)
        for window in windows where window.windowLevel == .normal && window.rootViewController?.presentedViewController != nil {
            window.rootViewController?.dismiss(animated: false)
        }
    }
}
