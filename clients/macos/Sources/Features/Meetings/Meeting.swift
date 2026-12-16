import Foundation
import KodosiBridge
import KodosiDesign
import KodosiListen

struct MeetingTarget: Decodable, Equatable {
    let sessionId: String
    let incarnationId: String
    let agent: String

    init?(_ session: RuntimeSession) {
        guard session.kind == .local, session.canControl, session.agent.isAgent, !session.isDosi else { return nil }
        sessionId = session.id
        incarnationId = session.incarnationId
        agent = session.agent.rawValue
    }

    var json: JSONValue {
        .object(["sessionId": .string(sessionId), "incarnationId": .string(incarnationId), "agent": .string(agent)])
    }
}

struct Meeting: Decodable {
    let call: String
    let source: String
    let file: String
}

extension CommandSink {
    func startMeeting(_ source: String, target: MeetingTarget?, notes: Bool, room: Bool) async throws -> Meeting {
        try await request("meeting.start", [
            "source": .string(source), "target": target?.json ?? .null,
            "utcOffsetMinutes": .int(Int64(TimeZone.current.secondsFromGMT() / 60)),
            "notes": .bool(notes), "room": .bool(room),
        ]).value("meeting")
    }

    func hear(call: String, side: ListenSide, words: [ListenWord], until: Double) throws {
        func milliseconds(_ seconds: Double) -> JSONValue {
            .int(Int64((min(86400, max(0, seconds)) * 1000).rounded()))
        }

        let words = words.map { word -> JSONValue in
            var fields: [String: JSONValue] = [
                "text": .string(word.text), "start": milliseconds(word.start), "end": milliseconds(word.end),
            ]
            if let speaker = word.speaker { fields["speaker"] = .int(Int64(speaker)) }
            return .object(fields)
        }
        let result = send("meeting.heard", [
            "call": .string(call), "side": .string(side.rawValue), "words": .array(words), "until": milliseconds(until),
        ])
        guard Self.didAcceptSynchronously(result) else {
            throw result.map(RuntimeError.rejected) ?? RuntimeError.unavailable
        }
    }

    func stopMeeting(_ call: String, incomplete: Bool = false) async throws {
        _ = try await request("meeting.stop", ["call": .string(call), "incomplete": .bool(incomplete)])
    }
}

private struct MeetingAction: Decodable {
    enum Kind: String, Decodable { case sources, start, status, stop }
    let kind: Kind
    let source: String?
    let notes: Bool?
    let everyoneKnows: Bool?
}

extension AppDependencies {
    func startMeeting(_ source: ListenSource, target: MeetingTarget?, notes: Bool, speech: UInt64? = nil) {
        guard !listener.busy, !listener.recordingOnHost else { return }
        if let target {
            guard session(target.sessionId).flatMap(MeetingTarget.init) == target else { return }
        } else {
            guard canAskDosi else { return }
            workbench.openDosi()
        }
        dosiDictation.end()
        listener.start(source, target: target, notes: notes, speech: speech)
    }

    func receiveMeeting(_ event: RuntimeEvent) throws {
        switch event.type {
        case "meeting.state":
            listener.follow(event.string("call"))
        case "meeting.notice":
            errorMessage = event.string("message")
        case "meeting.request":
            let ticket: String = try event.value("ticket")
            let target: MeetingTarget? = try event.value("target")
            let action: MeetingAction = try event.value("action")
            commandSink.perform("meeting.reply", [
                "ticket": .string(ticket), "report": .object(controlMeeting(action, target: target)),
            ])
        default:
            break
        }
    }

    private func controlMeeting(_ action: MeetingAction, target: MeetingTarget?) -> [String: JSONValue] {
        func clean(_ raw: String, limit: Int) -> String {
            var out = ""
            var bytes = 0
            for scalar in raw.unicodeScalars {
                let next: UnicodeScalar = CharacterSet.controlCharacters.contains(scalar) ? " " : scalar
                let width = next.utf8.count
                if bytes + width > limit { break }
                out.unicodeScalars.append(next)
                bytes += width
            }
            return out.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        func failure(_ message: String) -> [String: JSONValue] {
            let safe = clean(message, limit: 4096)
            return ["state": .string("failed"), "message": .string(safe.isEmpty ? String(localized: "That did not work.") : safe)]
        }
        switch action.kind {
        case .sources:
            let names = ListenSource.apps().map { clean($0.name, limit: 200) }.filter { !$0.isEmpty }
            return ["state": .string("sources"), "apps": .array(names.prefix(256).map(JSONValue.string))]
        case .start:
            guard !listener.busy, !listener.recordingOnHost else {
                return failure(String(localized: "A meeting is already being recorded."))
            }
            guard !SpeechAccount.shared.enabled else {
                return failure(String(localized: "Start the meeting in the Mac app to choose whether to send audio to Soniox."))
            }
            guard action.everyoneKnows == true, let name = action.source, let notes = action.notes,
                  let source = ListenSource.named(name, in: ListenSource.apps())
            else {
                return failure(String(localized: "Choose a meeting source."))
            }
            startMeeting(source, target: target, notes: notes)
            guard listener.busy else {
                return failure(listener.downloadError?.message ?? String(localized: "This session is not available"))
            }
            if !atWorkbench { askAttention() }
        case .stop:
            if listener.target == target { listener.stop() }
        case .status:
            break
        }
        guard listener.target == target else { return ["state": .string("off")] }
        switch listener.phase {
        case .preparing: return ["state": .string("preparing")]
        case .stopping: return ["state": .string("stopping")]
        case let .stopFailed(message): return failure(message)
        case .listening:
            guard let call = listener.call else { return ["state": .string("stopping")] }
            return ["state": .string("recording"), "source": .string(call.source), "file": .string(call.file)]
        case .off: return listener.problem.map(failure) ?? ["state": .string("off")]
        }
    }
}
