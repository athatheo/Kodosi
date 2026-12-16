import KodosiBridge
import KodosiDesign
import SwiftUI

struct FolderRoute: Hashable {
    let computer: String
    let path: String?
}

struct FolderPage: View {
    @Environment(\.theme) private var theme
    @Environment(\.dynamicTypeSize) private var typeSize
    let computer: String
    let path: String?
    let current: String?
    let open: (String) -> Void
    let pick: (String, LauncherState) -> Void
    @State private var browser: FolderBrowser
    @State private var search = ""

    init(
        launcher: LauncherState, computer: String, path: String?, current: String?, open: @escaping (String) -> Void,
        pick: @escaping (String, LauncherState) -> Void,
    ) {
        self.computer = computer
        self.path = path
        self.current = current
        self.open = open
        self.pick = pick
        _browser = State(initialValue: FolderBrowser(launcher: launcher))
    }

    var body: some View {
        VStack(spacing: 0) {
            if let listing = browser.listing {
                location(listing)
            }
            if let failure = browser.failure {
                ErrorNote(message: failure)
                    .padding(.horizontal, 20)
                    .accessibilityIdentifier("terminals.new.folder.failure")
            }
            if let listing = browser.listing {
                contents(listing).id(listing.path)
            } else if path == nil, let places = browser.launcher.places, !places.recent.isEmpty {
                recents(places)
            } else if browser.loading {
                Spinner(size: 20)
                    .accessibilityLabel(Text("Asking \(computer) for its folders"))
                    .frame(maxHeight: .infinity)
            } else if browser.failure != nil {
                Button("Try again") { Task { await load() } }.buttonStyle(.kodosi(.secondary))
                    .padding()
            }
        }
        .frame(maxWidth: 560)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(theme.colors.surface)
        .navigationTitle(browser.listing == nil && path == nil ? String(localized: "Recent folders") : computer)
        .navigationBarTitleDisplayMode(.inline)
        .task { await load() }
    }

    private func load() async {
        await browser.open(path, startWithRecents: path == nil)
    }

    private func location(_ listing: FolderList) -> some View {
        let layout = typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
            : AnyLayout(HStackLayout(spacing: 12))
        return layout {
            VStack(alignment: .leading, spacing: 3) {
                Text(verbatim: listing.name(of: listing.path))
                    .appTextStyle(.headline)
                if listing.shown(listing.path) != listing.name(of: listing.path) {
                    Text(verbatim: listing.shown(listing.path))
                        .appTextStyle(.monoCaption).foregroundStyle(theme.colors.inkMuted)
                }
            }
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isHeader)
            .frame(maxWidth: .infinity, alignment: .leading)
            if let parent = listing.parent {
                Button { navigate(parent) } label: {
                    HStack(spacing: 5) {
                        Image(icon: .arrowUp)
                        Text(verbatim: listing.path == listing.home ? parent : listing.name(of: parent))
                    }
                }
                .buttonStyle(.kodosi(.secondary))
                .disabled(browser.loading)
                .frame(maxWidth: typeSize.isAccessibilitySize ? nil : 145, alignment: .trailing)
                .accessibilityLabel(Text("Parent folder"))
                .accessibilityValue(Text(verbatim: listing.shown(parent)))
                .accessibilityIdentifier("terminals.new.folder.up")
            }
        }
        .lineLimit(1)
        .truncationMode(.middle)
        .padding(.horizontal, 20)
        .padding(.top, 12)
    }

    private func recents(_ places: FolderList) -> some View {
        let query = search.trimmingCharacters(in: .whitespacesAndNewlines)
        let matches = query.isEmpty ? places.recent : places.recent.filter {
            places.name(of: $0).localizedCaseInsensitiveContains(query)
                || places.shown($0).localizedCaseInsensitiveContains(query)
                || $0.localizedCaseInsensitiveContains(query)
        }
        return choices(matches, count: places.recent.count) { folder in
            Button { pick(folder, browser.launcher) } label: {
                SheetRow(title: places.name(of: folder), subtitle: places.shown(folder), monoSubtitle: true) {
                    IconTile(symbol: .folder, tint: TileTint.teal, size: 28)
                } trailing: {
                    if folder == current {
                        Image(icon: .check).font(.system(size: 12, weight: .bold)).foregroundStyle(theme.colors.accentStrong)
                    }
                }
            }
            .buttonStyle(ListRowButtonStyle())
            .accessibilityAddTraits(folder == current ? .isSelected : [])
            .accessibilityIdentifier("terminals.new.recent.\(AccessibilityIdentifier.token(folder))")
        }
        .safeAreaInset(edge: .bottom) {
            Button { open(places.home) } label: {
                Text("Choose a folder…").frame(maxWidth: .infinity)
            }
            .buttonStyle(.kodosi(.secondary))
            .padding(.horizontal, 20).padding(.vertical, 12)
            .background(theme.colors.surface)
            .accessibilityIdentifier("terminals.new.folder.choose")
        }
    }

    private func contents(_ listing: FolderList) -> some View {
        let query = search.trimmingCharacters(in: .whitespacesAndNewlines)
        let matches = query.isEmpty ? listing.folders : listing.folders.filter { $0.localizedCaseInsensitiveContains(query) }
        return ScrollViewReader { proxy in
            choices(matches, count: listing.folders.count) { name in
                Button { navigate(listing.child(name)) } label: {
                    SheetRow(title: name) {
                        Image(icon: .folder).foregroundStyle(theme.colors.inkMuted)
                    } trailing: {
                        Disclosure()
                    }
                }
                .buttonStyle(ListRowButtonStyle())
                .id(name)
                .accessibilityIdentifier("terminals.new.folder.\(AccessibilityIdentifier.token(name))")
            }
            .onAppear {
                if let previous = browser.previousChild { proxy.scrollTo(previous) }
            }
        }
        .safeAreaInset(edge: .bottom) {
            Button { pick(listing.path, browser.launcher) } label: {
                HStack(spacing: 8) {
                    if browser.loading {
                        Spinner(size: 16)
                    } else {
                        Image(icon: .check)
                    }
                    Text("Use \(listing.name(of: listing.path))").truncationMode(.middle)
                }
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(.kodosi(.primary, size: .large))
            .disabled(browser.loading)
            .padding(.horizontal, 20).padding(.vertical, 12)
            .background(theme.colors.surface)
            .accessibilityIdentifier("terminals.new.folder.use")
        }
    }

    private func navigate(_ path: String) {
        guard !browser.loading else { return }
        search = ""
        Task { await browser.open(path) }
    }

    @ContentBuilder private func choices(_ paths: [String], count: Int, @ContentBuilder row: @escaping (String) -> some View) -> some View {
        let list = ScrollView {
            if paths.isEmpty {
                Text(count == 0 ? String(localized: "No subfolders") : String(localized: "Nothing matches."))
                    .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                    .padding(20)
            } else {
                ListGroup { ForEach(paths, id: \.self, content: row) }
                    .padding(20)
            }
        }
        .scrollDismissesKeyboard(.interactively)
        if count > 7 || !search.isEmpty {
            list.pageSearch($search, prompt: Text("Find a folder"))
        } else {
            list
        }
    }
}
