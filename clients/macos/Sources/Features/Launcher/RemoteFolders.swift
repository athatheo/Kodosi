import KodosiBridge
import KodosiDesign
import SwiftUI

struct RecentFolders: View {
    let rows: [PickerRow]
    var loading = false
    let pick: (String) -> Void
    let close: () -> Void

    var body: some View {
        VStack(spacing: 0) {
            if !rows.isEmpty {
                PickerList(rows: rows, identifier: "launcher.list.folder", width: 364, pick: pick)
                Divider()
            }
            HStack {
                Button("Cancel", action: close)
                    .buttonStyle(.kodosi(.ghost))
                Spacer()
                Button("Choose a folder…") { pick(LauncherMenu.choose) }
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
    let close: () -> Void
    @State private var browser: FolderBrowser

    init(
        launcher: LauncherState, computer: String, system: ComputerPower.System?, current: String?,
        pick: @escaping (String) -> Void, close: @escaping () -> Void,
    ) {
        self.computer = computer
        self.system = system
        self.current = current
        self.pick = pick
        self.close = close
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
                RecentFolders(rows: rows, loading: browser.loading, pick: choose, close: close)
            }
        }
        .frame(width: 364)
        .task { await browser.open(startWithRecents: true) }
    }

    private var recent: [PickerRow] {
        guard let places = browser.launcher.places else { return [] }
        return LauncherMenu.folders(places.recent, places: places, current: current)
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
            rows: listing.folders.map { PickerRow(id: $0, title: $0) },
            identifier: "launcher.list.browse", width: 364, subfolders: true, initialHighlight: browser.previousChild,
            pick: { open(listing.child($0)) },
        )
        .id(listing.path)
        Divider()
        HStack {
            Button("Cancel", action: close)
                .buttonStyle(.kodosi(.ghost))
                .fixedSize()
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

    private func choose(_ id: String) {
        if id == LauncherMenu.choose {
            open(browser.launcher.places?.home)
        } else {
            pick(id)
        }
    }

    private func open(_ path: String?) {
        guard !browser.loading else { return }
        Task { await browser.open(path) }
    }
}
