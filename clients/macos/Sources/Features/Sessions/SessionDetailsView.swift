import KodosiBridge
import KodosiDesign
import SwiftUI

struct SessionDetailsView: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.closePanel) private var dismiss
    @Environment(\.theme) private var theme
    let session: RuntimeSession
    @State private var sharing = false
    @State private var name = ""
    @State private var confirmingLeave = false
    @State private var error: String?

    private var current: RuntimeSession? {
        deps.session(session.id)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            HStack(spacing: 14) {
                AgentMark(session: current ?? session, size: 44, activity: (current ?? session).mark(rested: .awake))
                VStack(alignment: .leading, spacing: 2) {
                    if current?.isOwner == true {
                        TextField("Name", text: $name)
                            .textFieldStyle(.plain).appTextStyle(.title).foregroundStyle(theme.colors.ink)
                            .onSubmit {
                                if let current {
                                    deps.rename(current, to: name)
                                }
                            }
                            .accessibilityIdentifier("panel.sessionDetails.name")
                    } else {
                        Text(current?.name ?? session.name).appTextStyle(.title).foregroundStyle(theme.colors.ink)
                    }
                    Text((current ?? session).agent.label).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                }
                Spacer()
                IconButton(title: "Close", symbol: .close, identifier: "panel.sessionDetails.close") { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }
            if let current {
                ListGroup {
                    ListRow(current.hostLabel, subtitle: hostState(current),
                            symbol: .computer(deps.hostSystem(current.hostDeviceId)), tint: TileTint.graphite)
                    if let place = current.place, let label = current.placeLabel {
                        ListRow(label, subtitle: current.runsAsRoot ? String(localized: "As root") : nil,
                                symbol: PlaceGlyph.symbol(for: place.kind), tint: TileTint.graphite)
                    } else if current.runsAsRoot {
                        ListRow(String(localized: "Runs as root"), symbol: .hash, tint: TileTint.amber)
                    }
                    if let path = current.workingDir {
                        ListRow(HostPath.folderName(path), subtitle: path, monoSubtitle: true,
                                symbol: .folder, tint: TileTint.amber)
                        {
                            if let directory = current.localDirectory {
                                Button("Open") { do { try NativeFiles.open(directory) } catch { self.error = error.localizedDescription } }
                                    .buttonStyle(.kodosi(.secondary, size: .small))
                            }
                        }
                    }
                    access(current)
                }
                if !current.isOwner, current.projectId == nil {
                    Button("Leave this session…") { confirmingLeave = true }
                        .buttonStyle(.kodosi(.ghost)).foregroundStyle(theme.colors.danger)
                        .accessibilityIdentifier("panel.sessionDetails.leave")
                }
            } else {
                Text("This session has ended.").appTextStyle(.body).foregroundStyle(theme.colors.inkMuted)
            }
            if let error {
                ErrorNote(message: error)
            }
        }
        .padding(24)
        .frame(width: 480)
        .buttonStyle(.kodosi(.secondary))
        .onAppear { name = current?.name ?? session.name }
        .onChange(of: current?.name) { _, value in
            if let value {
                name = value
            }
        }
        .onChange(of: deps.accountEpoch) { _, _ in dismiss() }
        .confirmationDialog("Leave this session?", isPresented: $confirmingLeave, titleVisibility: .visible) {
            Button("Leave", role: .destructive) { leave() }
        } message: {
            Text("You lose access until the owner shares it again. The session keeps running.")
        }
    }

    private func hostState(_ current: RuntimeSession) -> String? {
        if current.status == .offline || current.unreachable(online: deps.account.online) {
            return current.statusLabel(online: deps.account.online)
        }
        return current.isConnected ? current.pathLabel : current.message ?? current.statusLabel
    }

    @ContentBuilder
    private func access(_ current: RuntimeSession) -> some View {
        if deps.account.userId == nil {
            ListRow(String(localized: "Only on this Mac"),
                    subtitle: deps.account.signingIn ? String(localized: "Signing in…") : String(localized: "Sign in to share it"),
                    symbol: .lock, tint: TileTint.graphite)
        } else if !deps.account.localDeviceEnrolled {
            ListRow(String(localized: "Only on this Mac"), subtitle: String(localized: "Trust this Mac to share it"),
                    symbol: .lock, tint: TileTint.graphite)
        } else if !current.isOwner {
            ListRow(String(localized: "Shared by \(current.ownerName ?? current.hostLabel)"),
                    subtitle: current.projectName.map { String(localized: "In \($0)") }, symbol: .shared, tint: TileTint.blue)
        } else {
            let names = current.sharedWith.map(deps.personName)
            let title = current.projectName.map { String(localized: "Shared with project \($0)") }
                ?? (names.isEmpty ? String(localized: "Only you and your devices") : names.joined(separator: ", "))
            ListRow(title, subtitle: String(localized: "Encrypted end to end"), symbol: .shared, tint: TileTint.blue) {
                Button("Share…") { sharing = true }
                    .buttonStyle(.kodosi(.tinted, size: .small))
                    .kodosiPopover(isPresented: $sharing) { SessionSharingPopover(session: current) }
            }
        }
    }

    private func leave() {
        guard let current else { return }
        error = nil
        Task {
            do {
                try await deps.mutateSession("session.leave", session: current)
                dismiss()
            } catch { self.error = error.localizedDescription }
        }
    }
}
