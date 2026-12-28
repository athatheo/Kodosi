import KodosiApp
import KodosiBridge
import KodosiDesign
import SwiftUI

/// The folder that the session starts in.
struct LauncherFolderKey: View {
    @Environment(AppDependencies.self) private var deps
    let new: NewSession
    @Binding var menu: LauncherMenu?
    var placeholder: String?
    @State private var picking: Task<Void, Never>?

    private var computer: String? {
        new.place?.computer
    }

    var body: some View {
        let folder = placeholder == nil ? new.folder : new.chosenFolder
        let path = folder.map { computer == nil ? tilde($0) : new.launcher.places?.shown($0) ?? $0 }
        LauncherKey(
            title: path ?? placeholder ?? "~", boxed: true, monospaced: path != nil, maxWidth: 230, open: menu == .folder,
            identifier: "launcher.folder", label: placeholder ?? String(localized: "Folder"), help: path,
        ) {
            Image(icon: .folder.fill).font(scaled: 11, weight: .semibold).foregroundStyle(TileTint.teal)
        } accessory: {} action: {
            $menu.toggle(.folder)
        }
        .kodosiPopover(isPresented: $menu.shows(.folder), alignment: .leading) {
            let launcher = new.launcher
            if let computer {
                RemoteFolders(
                    launcher: launcher, computer: deps.computerName(computer), system: deps.power.system(of: computer), current: folder,
                ) { pick($0, on: launcher) }
            } else {
                RecentFolders(
                    rows: PickerRow.folders(recents, places: launcher.places, current: folder) { pick($0, on: launcher) }, browse: browse,
                )
                .task { _ = try? await launcher.folders() }
            }
        }
        .onDisappear { picking?.cancel() }
    }

    /// The folders of this Mac that a person can want again, the home folder last.
    private var recents: [String] {
        let home = deps.storageBootstrap.defaultWorkingDirectory?.path
        var seen = Set([home].compactMap(\.self))
        let recent = new.launcher.places?.recent ?? deps.sessions.entries.filter { $0.kind == .local }.compactMap(\.localDirectory)
        let candidates = [new.chosenFolder, deps.settings.lastWorkingDir].compactMap(\.self) + recent
        return candidates.filter { seen.insert($0).inserted } + [home].compactMap(\.self)
    }

    private func pick(_ folder: String, on launcher: LauncherState) {
        new.choose(folder: folder, on: launcher)
        menu = nil
    }

    private func browse() {
        menu = nil
        picking?.cancel()
        picking = Task { [new, launcher = new.launcher, folder = new.folder] in
            let message = placeholder ?? String(localized: "Choose a folder for the new session")
            if let folder = await pickWorkingDirectory(initialDirectory: folder, message: message), !Task.isCancelled {
                new.choose(folder: folder, on: launcher)
            }
        }
    }
}

struct RecentFolders: View {
    let rows: [PickerRow]
    var loading = false
    let browse: () -> Void

    var body: some View {
        VStack(spacing: 0) {
            if !rows.isEmpty {
                PickerList(rows: rows, identifier: "launcher.list.folder", width: 364)
                Divider()
            }
            HStack {
                Spacer()
                Button("Choose a folder…", action: browse)
                    .buttonStyle(.kodosi(.secondary))
                    .disabled(loading)
                    .accessibilityIdentifier("launcher.folder.choose")
            }
            .padding(12)
        }
        .frame(width: 364)
    }
}

struct RemoteFolders: View {
    @Environment(\.theme) private var theme
    let computer: String
    let system: ComputerPower.System?
    let current: String?
    let pick: (String) -> Void
    @State private var browser: FolderBrowser

    init(
        launcher: LauncherState, computer: String, system: ComputerPower.System?, current: String?,
        pick: @escaping (String) -> Void,
    ) {
        self.computer = computer
        self.system = system
        self.current = current
        self.pick = pick
        _browser = State(initialValue: FolderBrowser(launcher: launcher))
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                if browser.listing != nil, browser.launcher.places?.recent.isEmpty == false {
                    Button(action: browser.showRecents) {
                        HStack(spacing: 6) {
                            Image(icon: .chevronLeft).font(scaled: 11)
                            Text("Recent folders")
                        }
                    }
                    .buttonStyle(.kodosi(.ghost, size: .small))
                    .accessibilityIdentifier("launcher.folder.recents")
                } else if browser.listing == nil {
                    Text("Recent folders").appTextStyle(.subhead)
                }
                Spacer(minLength: 4)
                Image(icon: .computer(system)).font(scaled: 13)
                Text(verbatim: computer).appTextStyle(.footnote).truncationMode(.middle)
            }
            .foregroundStyle(theme.colors.inkMuted)
            .lineLimit(1)
            .frame(minHeight: 28)
            .padding(.horizontal, 14)
            .padding(.vertical, 7)
            Divider()
            if let failure = browser.failure {
                ErrorNote(message: failure).padding(10)
            }
            if let listing = browser.listing {
                contents(listing)
            } else {
                let rows = recent
                if browser.loading, rows.isEmpty {
                    Spinner(size: 16).padding()
                }
                RecentFolders(rows: rows, loading: browser.loading) { open(browser.launcher.places?.home) }
            }
        }
        .frame(width: 364)
        .task { await browser.open(startWithRecents: true) }
    }

    private var recent: [PickerRow] {
        guard let places = browser.launcher.places else { return [] }
        return PickerRow.folders(places.recent, places: places, current: current, pick: pick)
    }

    @ContentBuilder private func contents(_ listing: FolderList) -> some View {
        let name = listing.name(of: listing.path)
        HStack(spacing: 10) {
            Image(icon: .folder).font(scaled: 21).foregroundStyle(theme.colors.inkMuted)
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: name).appTextStyle(.headline)
                if listing.shown(listing.path) != name {
                    Text(verbatim: listing.shown(listing.path)).appTextStyle(.monoCaption).foregroundStyle(theme.colors.inkMuted)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .help(listing.path)
            if let parent = listing.parent {
                Button { open(parent) } label: {
                    HStack(spacing: 6) {
                        Image(icon: .arrowUp)
                        Text(verbatim: listing.path == listing.home ? parent : listing.name(of: parent))
                    }
                }
                .buttonStyle(.kodosi(.secondary, size: .small))
                .frame(maxWidth: 134, alignment: .trailing)
                .layoutPriority(1)
                .disabled(browser.loading)
                .keyboardShortcut(.upArrow, modifiers: .command)
                .help(parent)
                .accessibilityLabel(Text("Parent folder"))
                .accessibilityValue(Text(verbatim: listing.shown(parent)))
                .accessibilityIdentifier("launcher.folder.up")
            }
        }
        .truncationMode(.middle)
        .lineLimit(1)
        .padding(.horizontal, 14)
        .padding(.top, 12)
        PickerList(
            rows: listing.folders.map { name in PickerRow(id: name, title: name) { open(listing.child(name)) } },
            identifier: "launcher.list.browse", width: 364, subfolders: true, initialHighlight: browser.previousChild,
        )
        .id(listing.path)
        Divider()
        HStack {
            Spacer()
            Button { pick(listing.path) } label: {
                HStack(spacing: 6) {
                    if browser.loading {
                        Spinner(size: 13)
                    } else {
                        Image(icon: .check)
                    }
                    Text("Use \(name)").truncationMode(.middle)
                }
            }
            .buttonStyle(.kodosi(.primary))
            .disabled(browser.loading)
            .keyboardShortcut(.return, modifiers: .command)
            .help(listing.path)
            .accessibilityIdentifier("launcher.folder.use")
        }
        .padding(12)
    }

    private func open(_ path: String?) {
        guard !browser.loading else { return }
        Task { await browser.open(path) }
    }
}
