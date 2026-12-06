import LocalAuthentication
import SwiftUI
import UIKit

final class ShareController: UIViewController {
    private let inbox = ShareInbox.shared
    private var owner: ShareInbox.Owner?
    private var targets = ShareTargets()
    private var staging: ShareInbox.Item?
    private var work: Task<Void, Never>?

    override func viewDidLoad() {
        super.viewDidLoad()
        owner = try? inbox?.owner()
        if let owner {
            targets = (try? inbox?.targets(for: owner)) ?? ShareTargets()
        }
        let preview = ShareInput.summary(of: extensionContext?.inputItems ?? [])
        let form = ShareForm(
            available: owner != nil,
            targets: targets,
            preview: preview,
            send: { [weak self] destination, caption, outcome in
                self?.send(to: destination, caption: caption, outcome: outcome)
            },
            unlock: { [weak self] in await self?.unlockSessions() ?? false },
            done: { [weak self] in self?.extensionContext?.completeRequest(returningItems: nil) },
            cancel: { [weak self] in self?.cancel() },
        )
        let host = UIHostingController(rootView: form)
        addChild(host)
        view.addSubview(host.view)
        host.view.frame = view.bounds
        host.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        host.didMove(toParent: self)
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        clear()
    }

    private func send(to destination: ShareDestination, caption: String, outcome: @escaping (SendOutcome) -> Void) {
        guard work == nil, let inbox, let owner, let context = extensionContext else { return }
        work = Task {
            do {
                var item = try inbox.begin(for: owner, destination: destination)
                staging = item
                try await ShareInput.read(context.inputItems, caption: caption, into: &item, inbox: inbox)
                try Task.checkCancellation()
                try inbox.publish(item, for: owner)
                staging = nil
                let opened = await openContainingApp(ShareInbox.url(for: item.id))
                if opened {
                    context.completeRequest(returningItems: nil)
                } else {
                    outcome(.queuedForOpen)
                }
            } catch {
                if !Task.isCancelled {
                    outcome(.failed((error as? ShareInbox.Failure ?? .unreadable).localizedDescription))
                }
                clear()
            }
        }
    }

    private func openContainingApp(_ url: URL) async -> Bool {
        if let scene = view.window?.windowScene {
            return await open(url, in: scene)
        }
        var responder: UIResponder? = self
        while let current = responder {
            if let scene = current as? UIWindowScene {
                return await open(url, in: scene)
            }
            responder = current.next
        }
        return false
    }

    private func open(_ url: URL, in scene: UIWindowScene) async -> Bool {
        await withCheckedContinuation { answer in
            scene.open(url, options: nil) { opened in
                answer.resume(returning: opened)
            }
        }
    }

    private func unlockSessions() async -> Bool {
        let context = LAContext()
        guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: nil) else { return true }
        let reason = String(localized: "Unlock Kodosi to see your sessions.", table: "Share")
        return await (try? context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason)) == true
    }

    private func clear() {
        work?.cancel()
        work = nil
        if let staging {
            try? inbox?.remove(staging)
            self.staging = nil
        }
    }

    private func cancel() {
        clear()
        extensionContext?.cancelRequest(withError: CocoaError(.userCancelled))
    }
}

private enum SendOutcome {
    case queuedForOpen
    case failed(String)
}

private struct ShareForm: View {
    let available: Bool
    let targets: ShareTargets
    let preview: String?
    let send: (ShareDestination, String, @escaping (SendOutcome) -> Void) -> Void
    let unlock: () async -> Bool
    let done: () -> Void
    let cancel: () -> Void

    @State private var caption = ""
    @State private var chosenComputer: String?
    @State private var sending: ShareDestination?
    @State private var unlocked = false
    @State private var queued = false
    @State private var failure: String?

    init(
        available: Bool,
        targets: ShareTargets,
        preview: String?,
        send: @escaping (ShareDestination, String, @escaping (SendOutcome) -> Void) -> Void,
        unlock: @escaping () async -> Bool,
        done: @escaping () -> Void,
        cancel: @escaping () -> Void,
    ) {
        self.available = available
        self.targets = targets
        self.preview = preview
        self.send = send
        self.unlock = unlock
        self.done = done
        self.cancel = cancel
        _chosenComputer = State(initialValue: targets.preferredComputer?.device)
    }

    private var computer: ShareTargets.Computer? {
        targets.computers.first { $0.device == chosenComputer } ?? targets.preferredComputer
    }

    private var showsSessions: Bool {
        !targets.locked || unlocked
    }

    private var accent: Color {
        Color(uiColor: UIColor { traits in
            traits.userInterfaceStyle == .dark
                ? UIColor(red: 0xEA / 255, green: 0xA4 / 255, blue: 0x7E / 255, alpha: 1)
                : UIColor(red: 0x9A / 255, green: 0x45 / 255, blue: 0x16 / 255, alpha: 1)
        })
    }

    var body: some View {
        NavigationStack {
            List {
                if !available {
                    Text(verbatim: ShareInbox.Failure.signedOut.localizedDescription)
                        .accessibilityIdentifier("share.error")
                } else if queued {
                    Section {
                        Text("Open Kodosi to finish sending.", tableName: "Share")
                            .accessibilityIdentifier("share.queued")
                    }
                } else {
                    Section {
                        if let preview {
                            Text(verbatim: preview)
                                .font(.footnote)
                                .foregroundStyle(.secondary)
                                .lineLimit(2)
                        }
                        TextField(text: $caption, axis: .vertical) { Text("Add a message", tableName: "Share") }
                            .lineLimit(1 ... 4)
                            .disabled(sending != nil)
                    }
                    if let failure {
                        Section {
                            Text(verbatim: failure)
                                .foregroundStyle(.red)
                                .accessibilityIdentifier("share.error")
                        }
                    }
                    Section {
                        dosiRow
                    }
                    if !targets.sessions.isEmpty {
                        Section {
                            if showsSessions {
                                ForEach(targets.sessions) { session in
                                    sessionRow(session)
                                }
                            } else {
                                Button {
                                    Task {
                                        if await unlock() {
                                            unlocked = true
                                        }
                                    }
                                } label: {
                                    Label {
                                        Text("Unlock to choose a session", tableName: "Share")
                                    } icon: {
                                        Image(systemName: "lock")
                                    }
                                }
                                .disabled(sending != nil)
                                .accessibilityIdentifier("share.unlock")
                            }
                        } header: {
                            Text("Sessions", tableName: "Share")
                        }
                    }
                }
            }
            .navigationTitle(Text("Send to Kodosi", tableName: "Share"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    if queued {
                        Button("Done", action: done)
                    } else {
                        Button(role: .cancel, action: cancel)
                    }
                }
            }
        }
        .tint(accent)
    }

    private var dosiRow: some View {
        let destination = ShareDestination.dosi(device: computer?.device)
        return HStack(spacing: 12) {
            Button {
                trigger(destination)
            } label: {
                HStack(spacing: 12) {
                    Image(systemName: "sparkles")
                        .foregroundStyle(.tint)
                        .frame(width: 24)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(verbatim: "Dosi")
                            .foregroundStyle(.primary)
                        if let computer {
                            Text(verbatim: computer.name)
                                .font(.footnote)
                                .foregroundStyle(.secondary)
                        }
                    }
                    Spacer()
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(sending != nil)
            .accessibilityIdentifier("share.target.dosi")

            if targets.computers.count > 1 {
                Menu {
                    ForEach(targets.computers) { option in
                        Button {
                            chosenComputer = option.device
                        } label: {
                            if option.device == computer?.device {
                                Label(option.name, systemImage: "checkmark")
                            } else {
                                Text(verbatim: option.name)
                            }
                        }
                    }
                } label: {
                    Image(systemName: "desktopcomputer")
                        .foregroundStyle(.secondary)
                        .padding(6)
                }
                .disabled(sending != nil)
                .accessibilityLabel(Text("Choose a computer", tableName: "Share"))
            }

            Button {
                trigger(destination)
            } label: {
                if sending == destination {
                    ProgressView()
                } else {
                    Image(systemName: "arrow.up.circle.fill")
                        .foregroundStyle(.tint)
                        .font(.title3)
                }
            }
            .buttonStyle(.plain)
            .disabled(sending != nil)
        }
    }

    private func sessionRow(_ session: ShareTargets.Session) -> some View {
        let destination = ShareDestination.session(id: session.id)
        return Button {
            trigger(destination)
        } label: {
            HStack(spacing: 12) {
                Image(systemName: session.chat ? "bubble.left.and.text.bubble.right" : "terminal")
                    .foregroundStyle(.tint)
                    .frame(width: 24)
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: session.name)
                        .foregroundStyle(.primary)
                        .lineLimit(1)
                    if !session.subtitle.isEmpty {
                        Text(verbatim: session.subtitle)
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }
                }
                Spacer()
                if sending == destination {
                    ProgressView()
                } else {
                    Image(systemName: "arrow.up.circle.fill")
                        .foregroundStyle(.tint)
                        .font(.title3)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(sending != nil)
        .accessibilityIdentifier("share.target.session.\(session.id)")
    }

    private func trigger(_ destination: ShareDestination) {
        sending = destination
        failure = nil
        send(destination, caption) { result in
            sending = nil
            switch result {
            case .queuedForOpen:
                queued = true
            case let .failed(message):
                failure = message
            }
        }
    }
}
