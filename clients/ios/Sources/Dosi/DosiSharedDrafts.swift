import KodosiBridge
import KodosiDesign
import SwiftUI

struct DosiSharedDrafts: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.theme) private var theme
    @State private var target: DosiComputer?
    @State private var failure: String?

    init(computer: DosiComputer?) {
        _target = State(initialValue: computer)
    }

    var body: some View {
        let computers = model.dosiComputers
        let computer = computers.first { $0.device == target?.device }
        NavigationStack {
            List {
                Picker("Computer", selection: Binding(get: { target?.device }, set: { device in
                    target = computers.first { $0.device == device }
                })) {
                    Text("Choose a computer", tableName: "Share").tag(nil as String?)
                    if let target, computer == nil {
                        Text("\(target.name) is offline").tag(Optional(target.device))
                    }
                    ForEach(computers) { choice in
                        Text(verbatim: choice.name).tag(Optional(choice.device))
                    }
                }
                .accessibilityIdentifier("dosi.share.computer")
                .disabled(model.sendingShare != nil)
                .onChange(of: target, initial: true) { _, target in
                    model.reviewDevice = target?.device
                    failure = nil
                }
                if let failure {
                    Text(verbatim: failure).foregroundStyle(theme.colors.danger)
                }
                if model.dosiComputers.isEmpty {
                    Text("No computer is online")
                } else if let computer, model.sharedDrafts.contains(where: { !$0.names.isEmpty }), !model.dosiTakesFiles(on: computer) {
                    DosiFileConnectionNote()
                }
                ForEach(model.sharedDrafts) { draft in
                    Section {
                        if !draft.text.isEmpty {
                            Text(verbatim: draft.text).textSelection(.enabled)
                        }
                        if !draft.names.isEmpty {
                            MessageFiles(files: draft.names)
                        }
                        HStack {
                            Button("Delete", role: .destructive) {
                                do { try model.discardSharedDraft(draft) } catch { failure = error.localizedDescription }
                            }
                            .buttonStyle(.kodosi(.ghost, size: .small))
                            Spacer()
                            Button("Send") {
                                guard let computer else { return }
                                Task {
                                    do { try await model.sendSharedDraft(draft, to: computer) } catch {
                                        if model.shareOwner?.generation == draft.generation {
                                            failure = error.localizedDescription
                                        }
                                    }
                                }
                            }
                            .buttonStyle(.kodosi(.primary, size: .small))
                            .disabled(!model.dosiConnected || computer.map { draft.names.isEmpty || model.dosiTakesFiles(on: $0) } != true)
                            .accessibilityIdentifier("dosi.share.send")
                        }
                        .disabled(model.sendingShare != nil)
                    }
                }
            }
            .navigationTitle(Text("Shared drafts", tableName: "Share"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Close") { dismiss() } } }
        }
        .presentationDetents([.medium, .large])
        .kodosiSheet()
        .onDisappear { model.reviewDevice = nil }
        .onChange(of: model.sharedDrafts.isEmpty) { _, empty in
            if empty {
                dismiss()
            }
        }
    }
}

struct DosiFileConnectionNote: View {
    @Environment(\.theme) private var theme

    var body: some View {
        Label { Text("Open Kodosi on the selected computer to send files.", tableName: "Share") } icon: { Image(icon: .offline) }
            .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
    }
}

extension AppModel {
    func resolveSharedDrafts() {
        guard account.authResolved, !account.signingIn else {
            sharedDrafts = []
            return
        }
        bindSharedDrafts(to: account.isReady ? account.userId : nil)
    }

    func bindSharedDrafts(to account: String?) {
        do {
            shareOwner = try shareInbox?.bind(to: account)
            refreshSharedDrafts()
        } catch {
            shareOwner = nil
            sharedDrafts = []
        }
    }

    func refreshSharedDrafts() {
        guard account.isReady, inFront, let shareOwner, account.userId == shareOwner.account else {
            sharedDrafts = []
            return
        }
        sharedDrafts = (try? shareInbox?.drafts(for: shareOwner)) ?? []
    }

    func discardSharedDraft(_ draft: DosiShareInbox.Draft) throws {
        guard inFront, sendingShare == nil, shareOwner?.generation == draft.generation else { throw DosiShareInbox.Failure.signedOut }
        try shareInbox?.remove(draft)
        refreshSharedDrafts()
    }

    func sendSharedDraft(_ draft: DosiShareInbox.Draft, to computer: DosiComputer) async throws {
        guard sendingShare == nil, let inbox = shareInbox, let owner = shareOwner else { return }
        let epoch = accountEpoch
        func check() throws {
            guard inFront, account.isReady, accountEpoch == epoch, account.userId == owner.account,
                  shareOwner == owner, owner.generation == draft.generation, try inbox.drafts(for: owner).contains(draft)
            else {
                throw DosiShareInbox.Failure.signedOut
            }
            guard dosiConnected, reviewDevice == computer.device, dosiComputers.contains(where: { $0.device == computer.device }),
                  draft.names.isEmpty || dosiTakesFiles(on: computer)
            else {
                throw RuntimeError.unavailable
            }
        }
        try check()
        sendingShare = draft.id
        defer {
            if sendingShare == draft.id {
                sendingShare = nil
            }
        }
        let attachments = DraftAttachments()
        for file in inbox.files(of: draft) {
            attachments.attach(file: { file }, copied: false)
        }
        await attachments.prepared()
        guard attachments.refusal == nil, attachments.pictures.count + attachments.files.count == draft.names.count else {
            throw DosiShareInbox.Failure.unreadable
        }
        try check()
        try await dosi.send(draft.text, context: DosiContext(), to: computer, pictures: attachments.pictures.map(\.data), files: attachments.files.map(\.url))
        try inbox.remove(draft)
        refreshSharedDrafts()
    }
}
