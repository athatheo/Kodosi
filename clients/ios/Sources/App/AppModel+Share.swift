import Foundation
import KodosiBridge
import KodosiDesign

extension AppModel {
    func resolveShares() {
        guard account.authResolved, !account.signingIn else {
            return
        }
        bindShares(to: account.isReady ? account.userId : nil)
    }

    func bindShares(to account: String?) {
        do {
            shareOwner = try shareInbox?.bind(to: account)
            syncShareTargets()
            dispatchPendingShares()
        } catch {
            shareOwner = nil
        }
    }

    func syncShareTargets() {
        guard account.isReady, let inbox = shareInbox, let owner = shareOwner, account.userId == owner.account else {
            return
        }
        let computers = dosiComputers.map { ShareTargets.Computer(device: $0.device, name: $0.name) }
        let sessions = sessions.entries
            .filter { !$0.hidden && !$0.isDosi && $0.startingChat != true && $0.canOpen && $0.status != .offline }
            .sorted { left, right in
                if left.isOwner != right.isOwner {
                    return left.isOwner
                }
                if left.needsUser != right.needsUser {
                    return left.needsUser
                }
                return left.name.localizedCaseInsensitiveCompare(right.name) == .orderedAscending
            }
            .map { session in
                let subtitle = [session.folderName, session.agent.isAgent ? session.agent.label : nil, session.hostLabel]
                    .compactMap(\.self)
                    .filter { !$0.isEmpty }
                    .joined(separator: " · ")
                return ShareTargets.Session(
                    id: session.id,
                    name: session.name,
                    subtitle: subtitle,
                    agent: session.agent.rawValue,
                    chat: session.face != nil && session.agent.isAgent,
                    waiting: session.needsUser,
                    owner: session.isOwner,
                )
            }
        let next = ShareTargets(
            defaultComputer: dosiComputer?.device,
            computers: computers,
            sessions: sessions,
            locked: lock.enabled,
        )
        guard next != lastShareTargets else { return }
        lastShareTargets = next
        try? inbox.updateTargets(next, for: owner)
    }

    func openShare(_ id: UUID) {
        push.opened = nil
        requestedShare = id
        dispatchPendingShares()
    }

    func dispatchPendingShares() {
        guard inFront, account.isReady, sendingShare == nil,
              let inbox = shareInbox, let owner = shareOwner, account.userId == owner.account
        else { return }
        let items = (try? inbox.items(for: owner)) ?? []
        guard !items.isEmpty else {
            requestedShare = nil
            return
        }
        let next = requestedShare.flatMap { id in items.first { $0.id == id } } ?? items[0]
        if requestedShare == next.id {
            requestedShare = nil
        }
        let epoch = accountEpoch
        sendingShare = next.id
        switch next.destination {
        case let .dosi(device):
            if let device {
                dosiDevice = device
            }
            shareRoute = .dosi
        case let .session(sessionId):
            shareRoute = .session(sessionId)
        }
        Task {
            defer {
                if sendingShare == next.id {
                    sendingShare = nil
                }
                dispatchPendingShares()
            }
            await deliverShare(next, owner: owner, inbox: inbox, epoch: epoch)
        }
    }

    private func deliverShare(_ item: ShareInbox.Item, owner: ShareInbox.Owner, inbox: ShareInbox, epoch: UInt64) async {
        func stillValid() -> Bool {
            inFront && account.isReady && accountEpoch == epoch && account.userId == owner.account && shareOwner == owner
        }
        guard stillValid() else { return }
        switch item.destination {
        case let .dosi(device):
            await deliverShareToDosi(item, device: device, inbox: inbox, stillValid: stillValid)
        case let .session(sessionId):
            await deliverShareToSession(item, sessionId: sessionId, inbox: inbox, stillValid: stillValid)
        }
    }

    private func deliverShareToDosi(
        _ item: ShareInbox.Item,
        device: String?,
        inbox: ShareInbox,
        stillValid: () -> Bool,
    ) async {
        let ready = await waitUntil(seconds: 10, while: stillValid) {
            dosiConnected && dosiTargetComputer(device) != nil
        }
        guard stillValid() else { return }
        guard ready, let computer = dosiTargetComputer(device) else {
            let message = device == nil ? String(localized: "No computer is online") : String(localized: "Choose a computer", table: "Share")
            await fallbackToDosiComposer(item, inbox: inbox, message: message)
            return
        }
        dosiDevice = computer.device
        let attachments = await prepareAttachments(for: item, inbox: inbox)
        guard stillValid() else { return }
        guard let attachments else {
            try? inbox.remove(item)
            notices.show(ShareInbox.Failure.unreadable.localizedDescription)
            return
        }
        if !attachments.isEmpty {
            let connected = await connectDosiCanvas(on: computer, stillValid: stillValid)
            guard stillValid() else { return }
            if !connected {
                await fallbackToDosiComposer(
                    item, inbox: inbox,
                    message: String(localized: "Open Kodosi on the selected computer to send files.", table: "Share"),
                )
                return
            }
        }
        guard trustedDosiComputer(computer.device) != nil else {
            await fallbackToDosiComposer(item, inbox: inbox, message: String(localized: "Choose a computer", table: "Share"))
            return
        }
        do {
            try await dosi.send(
                item.text,
                context: DosiContext(),
                to: computer,
                pictures: attachments.pictures.map(\.data),
                files: attachments.files.map(\.url),
            )
            try? inbox.remove(item)
        } catch {
            guard stillValid() else { return }
            await fallbackToDosiComposer(item, inbox: inbox, message: error.localizedDescription)
        }
    }

    private func deliverShareToSession(
        _ item: ShareInbox.Item,
        sessionId: String,
        inbox: ShareInbox,
        stillValid: () -> Bool,
    ) async {
        if !sessions.loaded {
            sessions.list()
        }
        let found = await waitUntil(seconds: 10, while: stillValid) {
            (sessions.entries.notificationTarget(sessionId) ?? sessions.session(sessionId)) != nil
        }
        guard stillValid() else { return }
        guard found, var session = sessions.entries.notificationTarget(sessionId) ?? sessions.session(sessionId) else {
            try? inbox.remove(item)
            notices.show(String(localized: "This session is not available."))
            return
        }
        if session.id != sessionId { shareRoute = .session(session.id) }
        if !session.isConnected, session.canOpen {
            try? await sessions.open(session.id)
            _ = await waitUntil(seconds: 8, while: stillValid) {
                sessions.session(session.id)?.isConnected == true
            }
            guard stillValid() else { return }
            if let updated = sessions.session(session.id) {
                session = updated
            }
        }
        let attachments = await prepareAttachments(for: item, inbox: inbox)
        guard stillValid() else { return }
        guard let attachments else {
            try? inbox.remove(item)
            notices.show(ShareInbox.Failure.unreadable.localizedDescription)
            return
        }
        guard session.startingChat != true, session.canOpen else {
            try? inbox.remove(item)
            notices.show(String(localized: "This session is not available."))
            return
        }
        if session.face != nil, session.agent.isAgent {
            let chat = sessions.canvas.chat(session.id)
            do {
                try await chat.sendDirect(
                    item.text,
                    pictures: attachments.pictures.map(\.data),
                    files: attachments.files.map(\.url),
                )
                try? inbox.remove(item)
                return
            } catch {
                guard stillValid() else { return }
                await fallbackToChatComposer(item, chat: chat, inbox: inbox, message: error.localizedDescription)
                return
            }
        }
        guard session.canControl else {
            try? inbox.remove(item)
            notices.show(session.statusLabel(online: account.online))
            return
        }
        do {
            try await sendToTerminal(session: session, text: item.text, attachments: attachments)
            try? inbox.remove(item)
        } catch {
            guard stillValid() else { return }
            try? inbox.remove(item)
            notices.show(error.localizedDescription)
        }
    }

    private func sendToTerminal(session: RuntimeSession, text: String, attachments: DraftAttachments) async throws {
        let baseFields: [String: JSONValue] = [
            "sessionId": .string(session.id),
            "expectedRuntimeIncarnationId": .string(session.incarnationId),
        ]
        var hadFiles = false
        if attachments.files.isEmpty, attachments.pictures.count == 1 {
            hadFiles = true
            try await AgentPicture.withFiles([attachments.pictures[0].data]) { urls in
                var fields = baseFields
                fields["path"] = .string(urls[0].path)
                _ = try await commands.request("session.picture", fields)
            }
        } else if !attachments.pictures.isEmpty || !attachments.files.isEmpty {
            hadFiles = true
            let fileURLs = attachments.files.map(\.url)
            if attachments.pictures.isEmpty {
                var fields = baseFields
                fields["paths"] = .array(fileURLs.map { .string($0.path) })
                _ = try await commands.request("session.files", fields)
            } else {
                try await AgentPicture.withFiles(attachments.pictures.map(\.data)) { pictureURLs in
                    var fields = baseFields
                    fields["paths"] = .array((pictureURLs + fileURLs).map { .string($0.path) })
                    _ = try await commands.request("session.files", fields)
                }
            }
        }
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmed.isEmpty {
            var fields = baseFields
            fields["text"] = .string(hadFiles ? " " + trimmed : trimmed)
            fields["enter"] = .bool(false)
            _ = try await commands.request("session.input", fields)
        }
    }

    private func dosiTargetComputer(_ device: String?) -> DosiComputer? {
        guard let device else { return dosiComputer }
        return trustedDosiComputer(device)
    }

    private func connectDosiCanvas(on computer: DosiComputer, stillValid: () -> Bool) async -> Bool {
        if dosi.canvas(on: computer.device) == nil {
            _ = await waitUntil(seconds: 5, while: stillValid) { dosi.canvas(on: computer.device) != nil }
        }
        guard stillValid(), trustedDosiComputer(computer.device) != nil,
              let canvas = dosi.canvas(on: computer.device), canvas.isOwner else { return false }
        if canvas.isConnected {
            return true
        }
        guard canvas.canOpen else { return false }
        try? await sessions.open(canvas.id)
        let ready = await waitUntil(seconds: 8, while: stillValid) {
            dosi.canvas(on: computer.device)?.isConnected == true
        }
        return ready && stillValid()
    }

    private func prepareAttachments(for item: ShareInbox.Item, inbox: ShareInbox) async -> DraftAttachments? {
        let attachments = DraftAttachments()
        for file in inbox.files(of: item) {
            attachments.attach(file: { file }, copied: false)
        }
        await attachments.prepared()
        guard attachments.refusal == nil, attachments.pictures.count + attachments.files.count == item.names.count else {
            return nil
        }
        return attachments
    }

    private func fallbackToDosiComposer(_ item: ShareInbox.Item, inbox: ShareInbox, message: String) async {
        let trimmed = item.text.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmed.isEmpty {
            dosi.draft = dosi.draft.isEmpty ? trimmed : dosi.draft + "\n" + trimmed
        }
        for file in inbox.files(of: item) {
            dosi.attachments.attach(file: { try await FileCopy.make(of: file) }, copied: true)
        }
        await dosi.attachments.prepared()
        try? inbox.remove(item)
        notices.show(message)
    }

    private func fallbackToChatComposer(_ item: ShareInbox.Item, chat: SessionChat, inbox: ShareInbox, message: String) async {
        let trimmed = item.text.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmed.isEmpty {
            chat.write(trimmed)
        }
        for file in inbox.files(of: item) {
            chat.attachments.attach(file: { try await FileCopy.make(of: file) }, copied: true)
        }
        await chat.attachments.prepared()
        try? inbox.remove(item)
        notices.show(message)
    }

    private func waitUntil(seconds: Int, while stillValid: () -> Bool, _ condition: () -> Bool) async -> Bool {
        let deadline = ContinuousClock.now + .seconds(seconds)
        while !Task.isCancelled, stillValid() {
            if condition() {
                return true
            }
            if ContinuousClock.now >= deadline {
                return false
            }
            try? await Task.sleep(for: .milliseconds(50))
        }
        return false
    }
}
