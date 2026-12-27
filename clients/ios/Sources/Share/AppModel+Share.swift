import Foundation
import KodosiBridge
import KodosiDesign
import KodosiTerminalSessions
import UserNotifications

enum ShareTarget {
    case dosi(DosiComputer)
    case session(SessionAudience, name: String)

    var title: String {
        switch self {
        case let .dosi(computer): "Dosi · \(computer.name)"
        case let .session(_, name): name
        }
    }
}

enum ShareAction: Equatable {
    case message(destination: String)
    case dosi(conversation: String?)
    case paste(program: String?)
    case unavailable(String)
}

/// For whom the shares are, and whether the person can see them.
nonisolated struct ShareTerms: Equatable {
    let account: String?
    let reminders: Bool
    let unlocked: Bool
    let asked: Bool
}

extension AppModel {
    /// Nil until it is known who is signed in.
    var shareTerms: ShareTerms? {
        guard account.heard, !account.signingIn else { return nil }
        return ShareTerms(account: account.isReady ? account.userId : nil, reminders: push.shareReminders, unlocked: inFront, asked: asked == .shares)
    }

    /// Looks for shares, and shows new ones unless the person does something else.
    func resolveShares(review: Bool = false) {
        if locked { shares.reviewing = false }
        guard let terms = shareTerms else { return }
        do {
            let arrived = try shares.read(for: terms.account, reminders: terms.reminders, unlocked: terms.unlocked)
            guard terms.unlocked || terms.account == nil else { return }
            if !shares.items.isEmpty, review || terms.asked || arrived && asked == nil && !notes.raised {
                notes.lower()
                shares.reviewing = true
            }
            if terms.asked { asked = nil }
            UNUserNotificationCenter.current().removeDeliveredNotifications(withIdentifiers: [ShareInbox.reminder])
        } catch {
            if shares.owner?.account != account.userId { shares.reset() }
            if inFront { show(ShareInbox.Failure.unreadable.localizedDescription) }
        }
    }

    func chooseShareTarget(_ target: ShareTarget) {
        guard inFront, shares.sending == nil else { return }
        switch target {
        case let .session(session, _):
            asked = .place(.session(session.id))
        case let .dosi(computer):
            guard canChooseDosi(computer) else { return }
            dosi.pick(computer)
            asked = .place(.dosi)
        }
    }

    func canChooseDosi(_ computer: DosiComputer) -> Bool {
        !dosi.sending && dosiTalk.phase == .off &&
            (dosiComputer?.device == computer.device || dosi.draft.isEmpty && dosi.attachments.isEmpty)
    }

    private func reviewedSession(_ expected: SessionAudience) -> RuntimeSession? {
        guard let session = sessions.session(expected.id), !session.hidden, !session.isDosi, session.canOpen,
              session.audience == expected else { return nil }
        return session
    }

    func shareAction(for target: ShareTarget, files: Bool) -> ShareAction {
        let connecting = ShareAction.unavailable(String(localized: "Connecting…"))
        let changed = ShareAction.unavailable(String(localized: "This session changed. Choose a destination again.", table: "Share"))
        let waiting = ShareAction.unavailable(String(localized: "Answer the request in the session first.", table: "Share"))
        guard inFront, account.isReady else { return connecting }
        switch target {
        case let .dosi(computer):
            guard computer.device == dosiComputer?.device else { return changed }
            guard dosi.status.takesMessages, canChooseDosi(computer) else { return connecting }
            if !dosi.openQuestions.isEmpty { return waiting }
            if files, !dosiTakesFiles(on: computer) {
                return dosiAway(computer) ? .unavailable(String(localized: "\(computer.name) is offline")) : connecting
            }
            return .dosi(conversation: dosi.snapshot?.conversation?.id)
        case let .session(chosen, _):
            guard let session = reviewedSession(chosen) else { return changed }
            if session.hostOffline || session.unreachable { return .unavailable(session.statusLabel) }
            guard session.canControl, !session.waitsForConnection, session.startingChat != true,
                  visits.watchingSessionId == session.id else { return connecting }
            if session.shownFace == .chat {
                let chat = sessions.chats.chat(session.id)
                if let failure = chat.failure { return .unavailable(failure) }
                guard session.face != nil, let destination = chat.messageDestination else { return connecting }
                return .message(destination: destination)
            }
            // A paste would answer what the terminal asks.
            if session.needsUser { return waiting }
            guard sessions.live[session.id]?.state == .rendered else { return connecting }
            return .paste(program: session.program)
        }
    }

    func sendShare(_ item: ShareInbox.Item, attachments: DraftAttachments, to target: ShareTarget, action: ShareAction) async throws {
        guard shares.sending == nil, shares.reviewing, inFront, !item.damaged, attachments.preparing == 0,
              attachments.pictures.count + attachments.files.count == item.names.count,
              try shares.holds(item), shareAction(for: target, files: !item.names.isEmpty) == action
        else { throw RuntimeError.unavailable }
        let epoch = accountEpoch
        shares.sending = item.id
        defer { if accountEpoch == epoch { shares.sending = nil } }
        // A crash after submission must preserve the original and show a warning. A retry requires user action.
        var marked = item
        marked.attempted = target.title
        try shares.save(marked)
        let text = item.text.trimmingCharacters(in: .whitespacesAndNewlines)
        // Writing pictures to disk can suspend after the user has reviewed who will receive them.
        @MainActor func stillCurrent() -> Bool {
            guard case let .session(expected, _) = target, let session = reviewedSession(expected), session.canControl else { return false }
            switch action {
            case .message: return session.shownFace == .chat
            case let .paste(program): return session.shownFace == .terminal && session.program == program
            default: return false
            }
        }
        do {
            switch (target, action) {
            case let (.session(session, _), .message(destination)):
                try await sessions.chats.chat(session.id).sendShared(text, attachments: attachments, to: destination, stillCurrent: stillCurrent)
            case let (.session(session, _), .paste):
                try await commands.paste(into: session.id, incarnation: session.incarnationId, text: text,
                                         pictures: attachments.pictures.map(\.data), files: attachments.files.map(\.url), stillCurrent: stillCurrent)
            case let (.dosi(computer), .dosi):
                try await dosi.send(text, context: DosiContext(), to: computer,
                                    pictures: attachments.pictures.map(\.data), files: attachments.files.map(\.url))
            default: throw RuntimeError.unavailable
            }
        } catch {
            if accountEpoch == epoch {
                switch error {
                case RuntimeError.notSent, RuntimeError.rejected, RuntimeError.unavailable: try shares.save(item)
                default: break
                }
            }
            throw error
        }
        guard accountEpoch == epoch else { return }
        try shares.discard(marked)
        shares.reviewing = false
        guard inFront else { return }
        if case .paste = action {
            confirm(String(localized: "Pasted without Return", table: "Share"))
        } else {
            confirm(String(localized: "Sent to \(target.title)", table: "Share"))
        }
    }
}
