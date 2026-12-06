import SwiftUI
import UIKit

final class ShareController: UIViewController {
    private let inbox = DosiShareInbox.shared
    private var owner: DosiShareInbox.Owner?
    private var staging: DosiShareInbox.Draft?
    private var work: Task<Void, Never>?

    override func viewDidLoad() {
        super.viewDidLoad()
        owner = try? inbox?.owner()
        let form = ShareForm(available: owner != nil, save: { [weak self] caption, failed in self?.save(caption, failed: failed) },
                             cancel: { [weak self] in self?.cancel() })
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

    private func save(_ caption: String, failed: @escaping (String) -> Void) {
        guard work == nil, let inbox, let owner, let context = extensionContext else { return }
        work = Task {
            do {
                var draft = try inbox.begin(for: owner)
                staging = draft
                try await ShareInput.read(context.inputItems, caption: caption, into: &draft, inbox: inbox)
                try Task.checkCancellation()
                try inbox.publish(draft, for: owner)
                staging = nil
                context.completeRequest(returningItems: nil)
            } catch {
                if !Task.isCancelled {
                    failed((error as? DosiShareInbox.Failure ?? .unreadable).localizedDescription)
                }
                clear()
            }
        }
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

private struct ShareForm: View {
    let available: Bool
    let save: (String, @escaping (String) -> Void) -> Void
    let cancel: () -> Void
    @State private var caption = ""
    @State private var saving = false
    @State private var failure: String?

    var body: some View {
        NavigationStack {
            Form {
                if available {
                    Section {
                        TextField(text: $caption, axis: .vertical) { Text("Add a message", tableName: "Share") }
                            .lineLimit(1 ... 6).disabled(saving)
                    } footer: {
                        Text("Open Kodosi to choose a computer and send.", tableName: "Share")
                    }
                }
                if let failure = available ? failure : DosiShareInbox.Failure.signedOut.localizedDescription {
                    Text(verbatim: failure).accessibilityIdentifier("share.error")
                }
            }
            .navigationTitle(Text(verbatim: "Dosi"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(role: .cancel, action: cancel) }
                ToolbarItem(placement: .confirmationAction) {
                    Button {
                        saving = true
                        failure = nil
                        save(caption) {
                            failure = $0
                            saving = false
                        }
                    } label: {
                        if saving {
                            ProgressView()
                        } else {
                            Text("Save draft", tableName: "Share")
                        }
                    }
                    .disabled(!available || saving)
                    .accessibilityIdentifier("share.save")
                }
            }
        }
    }
}
