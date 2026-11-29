import KodosiBridge
import KodosiDesign
import SwiftUI
import UIKit

/// A place of the app with pages of its own.
enum MainTab: Hashable {
    case terminals, projects, dosi, machines, settings

    var title: String {
        switch self {
        case .terminals: String(localized: "Terminals")
        case .projects: String(localized: "Projects")
        case .dosi: String(localized: "Dosi")
        case .machines: String(localized: "My machines")
        case .settings: String(localized: "Settings")
        }
    }

    var symbol: String {
        switch self {
        case .terminals: "apple.terminal"
        case .projects: "square.grid.2x2"
        case .dosi: "eyes"
        case .machines: "desktopcomputer"
        case .settings: "gearshape"
        }
    }
}

/// What the bar of a narrow screen shows beside Terminals. The page of the bar's last key lists the rest.
enum BarCompanion: String, CaseIterable {
    case dosi, projects, notes, machines

    static let storageKey = "bar.companion"

    /// The place with pages of its own. My notes have none: they open over the app.
    var place: MainTab? {
        switch self {
        case .dosi: .dosi
        case .projects: .projects
        case .machines: .machines
        case .notes: nil
        }
    }

    var title: String {
        place?.title ?? String(localized: "My notes")
    }

    var symbol: String {
        place?.symbol ?? "note.text"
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
    @Environment(\.horizontalSizeClass) private var sizeClass
    @AppStorage(BarCompanion.storageKey) private var companion = BarCompanion.dosi
    @State private var key = BarKey.place(.terminals)
    @State private var terminals = NavigationPath()
    @State private var projects = NavigationPath()
    @State private var dosi = NavigationPath()
    @State private var machines = NavigationPath()
    @State private var settings = NavigationPath()
    /// The pages over the list of a narrow bar's last key. `listed` is the place of the first one.
    @State private var more = NavigationPath()
    @State private var listed: MainTab?

    /// A narrow bar has room for three keys. A wide screen shows each place.
    private var narrow: Bool {
        sizeClass != .regular
    }

    var body: some View {
        TabView(selection: chosen) {
            place(.terminals)
            place(.projects).hidden(narrow && companion != .projects)
            place(.dosi).hidden(narrow && companion != .dosi)
            Tab(BarCompanion.notes.title, systemImage: BarCompanion.notes.symbol, value: BarKey.notes) { NotesPlace() }
                .hidden(!narrow || companion != .notes)
            place(.settings).hidden(narrow)
            place(.machines).hidden(narrow && companion != .machines)
            Tab(String(localized: "More"), systemImage: "ellipsis", value: BarKey.more) {
                NavigationStack(path: $more) {
                    MoreHome(rest: rest, calls: calls, open: { show($0) }, notes: { model.notes.raise(.fill) })
                        .navigationDestination(for: MainTab.self) { place in
                            home(place).environment(\.openRoute, OpenRouteAction(in: place) { more.append($0) })
                        }
                }
                .tint(theme.colors.ink)
            }
            .badge(rest.compactMap(\.place).reduce(calls(.settings)) { $0 + calls($1) })
            .hidden(!narrow)
        }
        .tabViewStyle(.sidebarAdaptable)
        .tabBarMinimizeBehavior(.onScrollDown)
        .tint(theme.colors.accentStrong)
        .myNotes(sheet: !narrow || companion != .notes)
        .onChange(of: more.isEmpty) { _, empty in
            if empty {
                listed = nil
            }
        }
        .onChange(of: narrow) { _, _ in settle() }
        .onChange(of: companion) { _, _ in settle() }
        .onChange(of: model.terminals.sessions, initial: true) { _, sessions in model.push.remember(sessions) }
        .task(id: model.push.opened) {
            guard let terminal = model.push.opened else { return }
            let target = await model.terminals.notificationTarget(terminal)
            guard !Task.isCancelled else { return }
            model.push.opened = nil
            PresentedScreens.close()
            show(.terminals, pages: target.map { [TerminalRoute(sessionId: $0.id)] } ?? [])
        }
        .onChange(of: model.openedInvite != nil, initial: true) { _, opened in
            guard opened else { return }
            show(.settings, pages: [PeopleRoute()])
        }
    }

    /// A second touch of the last key goes back to its list.
    private var chosen: Binding<BarKey> {
        Binding(
            get: { key },
            set: { next in
                if next == .more, key == .more {
                    more = NavigationPath()
                }
                key = next
            },
        )
    }

    /// After the screen's width or the bar's setting changes, the place in view keeps its key, or becomes a page
    /// of the last key. The pages that were open over it do not go with it.
    private func settle() {
        switch key {
        case let .place(place):
            show(place)
        case .more:
            if !narrow {
                show(listed ?? .settings)
            }
        case .notes:
            if !narrow || companion != .notes {
                key = .place(.terminals)
            }
        }
    }

    /// What the page of a narrow bar's last key lists before Settings.
    private var rest: [BarCompanion] {
        [.projects, .dosi, .machines, .notes].filter { $0 != companion }
    }

    private func keyed(_ place: MainTab) -> Bool {
        !narrow || place == .terminals || place == companion.place
    }

    private func place(_ place: MainTab) -> some TabContent<BarKey> {
        Tab(place.title, systemImage: place.symbol, value: BarKey.place(place)) {
            let path = path(place)
            NavigationStack(path: path) { home(place) }
                .environment(\.openRoute, OpenRouteAction(in: place) { path.wrappedValue.append($0) })
                .tint(theme.colors.ink)
        }
        .badge(calls(place))
    }

    @ContentBuilder
    private func home(_ place: MainTab) -> some View {
        switch place {
        case .terminals: TerminalsHome()
        case .projects: ProjectsHome()
        case .dosi: DosiHome { show($0) }
        case .machines: MachinesHome()
        case .settings: SettingsHome()
        }
    }

    private func path(_ place: MainTab) -> Binding<NavigationPath> {
        switch place {
        case .terminals: $terminals
        case .projects: $projects
        case .dosi: $dosi
        case .machines: $machines
        case .settings: $settings
        }
    }

    /// Brings a place into view: by its own key, or as a page of a narrow bar's last key.
    private func show(_ place: MainTab) {
        if keyed(place) {
            key = .place(place)
        } else {
            key = .more
            more = NavigationPath([place])
            listed = place
        }
    }

    /// Brings a place into view with these pages open over its first page.
    private func show(_ place: MainTab, pages: [some Hashable]) {
        show(place)
        if keyed(place) {
            path(place).wrappedValue = NavigationPath(pages)
        } else {
            pages.forEach { more.append($0) }
        }
    }

    private func calls(_ place: MainTab) -> Int {
        switch place {
        case .terminals:
            return model.terminals.needsYou.count
        case .projects:
            return model.projects.invitations.count + model.projects.entries.count(where: \.unread)
        case .dosi:
            let questions = model.dosi.openQuestions.count
            return questions > 0 ? questions : model.dosi.unseen ? 1 : 0
        case .machines:
            return 0
        case .settings:
            return model.people.incoming.count + model.account.deviceRequests.count + (model.account.otherDeviceReset == nil ? 0 : 1)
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
