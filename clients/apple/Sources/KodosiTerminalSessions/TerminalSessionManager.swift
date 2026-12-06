import Foundation
import KodosiBridge
import KodosiKit
import KodosiTerminal
import Observation
import os

@MainActor
public final class ManagedTerminalSession {
    public let renderer: TerminalRendererSession
    public let token: TerminalConnectionToken
    public let resizeAuthority: TerminalResizeAuthorityCell
    public let resizeDelivery: ResizeDeliveryState
    public let runtimeIncarnationId: String
    var pendingResize: Task<Void, Never>?
    let controls = RuntimeEventInbox(maximumBytes: 4 * 1024 * 1024, maximumCount: 64)
    var controlTask: Task<Void, Never>?
    var runtimeConnected = false
    var restoredSurfaceGeneration: UInt64 = 0

    init(
        renderer: TerminalRendererSession,
        token: TerminalConnectionToken,
        resizeAuthority: TerminalResizeAuthorityCell,
        resizeDelivery: ResizeDeliveryState,
        runtimeIncarnationId: String,
    ) {
        self.renderer = renderer
        self.token = token
        self.resizeAuthority = resizeAuthority
        self.resizeDelivery = resizeDelivery
        self.runtimeIncarnationId = runtimeIncarnationId
    }
}

public enum TerminalRenderState: Equatable, Sendable {
    case connecting
    case rendered
    case closed(String?)
    case failed(String)
}

@MainActor
@Observable
public final class TerminalSessionManager {
    public typealias Disconnect = @MainActor (
        _ sessionId: String,
        _ subscriptionId: String,
        _ subscriptionGeneration: UInt64,
    ) -> Void

    private var inputErrorsBySession: [String: String] = [:]
    private var filesBySession: [String: TerminalFile] = [:]
    var renderStateBySession: [String: TerminalRenderState] = [:]
    var resizeNotesBySession: [String: String] = [:]
    private var runtimeIncarnationsBySession: [String: String] = [:]
    private var resizeAuthorityBySession: [String: Bool] = [:]
    private var looksBySession: [String: TerminalLook] = [:]

    let runtimeHandle: RuntimeHandle
    private let commandSink: CommandSink
    private let style: @MainActor (TerminalLook) -> TerminalStyle
    let beep: @MainActor () -> Void
    let onFocusResult: @MainActor (String, String, String, Bool) -> Void
    private let disconnectTerminal: Disconnect
    var sessions: [String: ManagedTerminalSession] = [:]

    public init(
        runtimeHandle: RuntimeHandle,
        commandSink: CommandSink,
        style: @escaping @MainActor (TerminalLook) -> TerminalStyle,
        disconnectTerminal: Disconnect? = nil,
        beep: @escaping @MainActor () -> Void = {},
        onFocusResult: @escaping @MainActor (String, String, String, Bool) -> Void = { _, _, _, _ in },
    ) {
        self.runtimeHandle = runtimeHandle
        self.commandSink = commandSink
        self.style = style
        self.disconnectTerminal = disconnectTerminal ?? { sessionId, subscriptionId, subscriptionGeneration in
            runtimeHandle.disconnectTerminal(
                sessionId: sessionId,
                subscriptionId: subscriptionId,
                subscriptionGeneration: subscriptionGeneration,
            )
        }
        self.beep = beep
        self.onFocusResult = onFocusResult
    }

    public func restyle() {
        for (sessionId, managed) in sessions {
            managed.renderer.setStyle(style(look(of: sessionId)))
        }
    }

    private func look(of sessionId: String) -> TerminalLook {
        looksBySession[sessionId] ?? .dark
    }

    public func session(for sessionId: String) -> ManagedTerminalSession {
        if let existing = sessions[sessionId] {
            return existing
        }
        return replaceSession(sessionId: sessionId)
    }

    private func reconcileSession(_ sessionId: String) {
        guard let existing = sessions[sessionId],
              !existing.token.isActive
        else { return }
        _ = replaceSession(sessionId: sessionId)
    }

    public func reconcile(with catalog: [RuntimeSession]) {
        let visible = catalog.filter { $0.connectionState != .blocked }
        reconcileSessions(
            liveSessionIds: Set(visible.map(\.id)),
            runtimeIncarnations: Dictionary(uniqueKeysWithValues: visible.map { ($0.id, $0.incarnationId) }),
            resizeAuthority: Dictionary(uniqueKeysWithValues: visible.map { ($0.id, $0.canControl) }),
            looks: Dictionary(uniqueKeysWithValues: visible.map { ($0.id, $0.terminalLook) }),
        )
    }

    public func reconcileSessions(
        liveSessionIds: Set<String>,
        runtimeIncarnations: [String: String] = [:],
        resizeAuthority: [String: Bool] = [:],
        looks: [String: TerminalLook] = [:],
    ) {
        let previousLooks = looksBySession
        looksBySession = looks
        for (sessionId, managed) in sessions where liveSessionIds.contains(sessionId) {
            let current = look(of: sessionId)
            if current != previousLooks[sessionId] ?? .dark {
                managed.renderer.setStyle(style(current))
            }
        }
        let replacedSessionIds: Set<String> = Set(sessions.compactMap { sessionId, managed -> String? in
            guard let incarnation = runtimeIncarnations[sessionId],
                  incarnation != managed.runtimeIncarnationId
            else { return nil }
            return sessionId
        })
        runtimeIncarnationsBySession = runtimeIncarnations
        let previousResizeAuthority = resizeAuthorityBySession
        resizeAuthorityBySession = resizeAuthority
        for (sessionId, managed) in sessions {
            let isAllowed = resizeAuthority[sessionId] == true
            managed.resizeAuthority.update(isAllowed)
            if !isAllowed || previousResizeAuthority[sessionId] != isAllowed {
                managed.resizeDelivery.reset()
            }
            if isAllowed, previousResizeAuthority[sessionId] != true, let viewport = managed.renderer.currentViewport {
                resizeViewport(viewport, sessionId: sessionId, surfaceGeneration: managed.renderer.nativeSurfaceGeneration)
            }
        }
        for sessionId in replacedSessionIds {
            releaseSession(for: sessionId)
        }

        let releasedSessionIds = Set(sessions.keys).subtracting(liveSessionIds)
        for sessionId in releasedSessionIds {
            releaseSession(for: sessionId)
        }
        for sessionId in liveSessionIds {
            reconcileSession(sessionId)
        }
    }

    private func replaceSession(sessionId: String) -> ManagedTerminalSession {
        let previous = sessions.removeValue(forKey: sessionId)
        previous?.renderer.releaseLeftView()
        previous?.pendingResize?.cancel()
        previous?.controls.close()
        previous?.controlTask?.cancel()
        previous?.resizeDelivery.reset()
        previous?.token.deactivate()
        resizeNotesBySession.removeValue(forKey: sessionId)
        TerminalInputQueue.shared.cancel(sessionId: sessionId)
        if let previous {
            disconnectTerminal(
                sessionId,
                previous.token.subscriptionId,
                previous.token.subscriptionGeneration,
            )
        }
        let managed = createSession(sessionId: sessionId)
        sessions[sessionId] = managed
        return managed
    }

    func refreshRendererSession(
        sessionId: String,
        expectedToken: TerminalConnectionToken,
    ) {
        guard let existing = sessions[sessionId],
              existing.token === expectedToken,
              existing.token.isActive
        else { return }
        runtimeHandle.refreshTerminal(
            sessionId: sessionId,
            subscriptionId: existing.token.subscriptionId,
            subscriptionGeneration: existing.token.subscriptionGeneration,
        )
    }

    public func releaseSession(for sessionId: String) {
        let existing = sessions.removeValue(forKey: sessionId)
        existing?.renderer.releaseLeftView()
        existing?.pendingResize?.cancel()
        existing?.controls.close()
        existing?.controlTask?.cancel()
        existing?.resizeDelivery.reset()
        existing?.token.deactivate()
        inputErrorsBySession.removeValue(forKey: sessionId)
        filesBySession.removeValue(forKey: sessionId)
        renderStateBySession.removeValue(forKey: sessionId)
        resizeNotesBySession.removeValue(forKey: sessionId)
        TerminalInputQueue.shared.cancel(sessionId: sessionId)
        guard let existing else { return }
        disconnectTerminal(
            sessionId,
            existing.token.subscriptionId,
            existing.token.subscriptionGeneration,
        )
    }

    private func createSession(sessionId: String) -> ManagedTerminalSession {
        Logger.terminal.info("Creating terminal session for \(sessionId)")
        let lastResize = ResizeDeliveryState()
        let token = TerminalConnectionToken()
        let runtimeIncarnationId = runtimeIncarnationsBySession[sessionId] ?? ""
        let resizeAuthority = TerminalResizeAuthorityCell(
            resizeAuthorityBySession[sessionId] == true,
        )
        let inputFailure: @Sendable (TerminalInputFailure) -> Void = { [weak self, token] failure in
            guard token.isActive else { return }
            Task { @MainActor [weak self, token] in
                guard token.isActive else { return }
                self?.recordInputFailure(failure, sessionId: sessionId)
            }
        }
        let writer = TerminalWriteContext(
            sessionId: sessionId,
            runtimeHandle: runtimeHandle,
            token: token,
            runtimeIncarnationId: runtimeIncarnationId,
            onFailure: inputFailure,
        )

        let renderer = TerminalRendererSession(
            write: { data in
                writer.send(data)
            },
            resize: { [weak self, token] viewport, surfaceGeneration in
                Task { @MainActor [weak self, token] in
                    guard token.isActive else { return }
                    self?.resizeViewport(viewport, sessionId: sessionId, surfaceGeneration: surfaceGeneration)
                }
            },
            onSurfaceAttached: { [weak self, token] _ in
                guard token.isActive else { return }
                self?.connectToRuntimeIfNeeded(sessionId: sessionId, token: token)
            },
        )

        #if os(macOS)
            renderer.onLeftViewEvicted = { [weak self, token] in
                Task { @MainActor [weak self, token] in
                    guard let self,
                          token.isActive,
                          let managed = sessions[sessionId],
                          managed.token === token,
                          !managed.renderer.hasLiveView
                    else { return }
                    releaseSession(for: sessionId)
                }
            }
        #endif
        renderer.pasteFiles = { [weak self, token] files in
            guard token.isActive else { return }
            self?.pasteFiles(files, sessionId: sessionId)
        }
        renderer.pastePicture = { [weak self, token] picture in
            guard token.isActive else { return }
            self?.pastePicture(picture, sessionId: sessionId)
        }
        renderer.setStyle(style(look(of: sessionId)))
        renderStateBySession[sessionId] = .connecting

        return ManagedTerminalSession(
            renderer: renderer,
            token: token,
            resizeAuthority: resizeAuthority,
            resizeDelivery: lastResize,
            runtimeIncarnationId: runtimeIncarnationId,
        )
    }

    func noteCheckpointRestored(
        sessionId: String,
        token: TerminalConnectionToken,
        surfaceGeneration: UInt64,
    ) {
        guard token.isActive,
              let managed = sessions[sessionId],
              managed.token === token
        else { return }
        managed.restoredSurfaceGeneration = surfaceGeneration
        renderStateBySession[sessionId] = .rendered
        managed.pendingResize?.cancel()
        if let viewport = managed.renderer.currentViewport {
            deliverResize(viewport, to: managed, sessionId: sessionId, surfaceGeneration: surfaceGeneration)
        }
    }

    public func takeSize(for sessionId: String) {
        guard let managed = sessions[sessionId], let viewport = managed.renderer.currentViewport else { return }
        managed.resizeDelivery.reset()
        resizeViewport(viewport, sessionId: sessionId, surfaceGeneration: managed.renderer.nativeSurfaceGeneration)
    }

    func noteHostSize(_ host: TerminalViewport, sessionId: String, token: TerminalConnectionToken) {
        guard resizeNotesBySession[sessionId] != nil,
              let managed = sessions[sessionId], managed.token === token,
              let asked = managed.renderer.currentViewport,
              asked.columns == host.columns, asked.rows == host.rows
        else { return }
        resizeNotesBySession.removeValue(forKey: sessionId)
    }

    private func resizeViewport(_ viewport: TerminalViewport, sessionId: String, surfaceGeneration: UInt64) {
        guard let managed = sessions[sessionId], managed.token.isActive,
              renderStateBySession[sessionId] == .rendered else { return }
        managed.pendingResize?.cancel()
        managed.pendingResize = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(25))
            guard let self, !Task.isCancelled, managed.token.isActive, managed.renderer.nativeSurfaceGeneration == surfaceGeneration else { return }
            deliverResize(viewport, to: managed, sessionId: sessionId, surfaceGeneration: surfaceGeneration)
        }
    }

    private func deliverResize(
        _ viewport: TerminalViewport, to managed: ManagedTerminalSession, sessionId: String, surfaceGeneration: UInt64,
    ) {
        TerminalResizeContext(
            sessionId: sessionId, commandSink: commandSink, lastResize: managed.resizeDelivery,
            resizeAuthority: managed.resizeAuthority, token: managed.token,
            runtimeIncarnationId: managed.runtimeIncarnationId, surfaceGeneration: surfaceGeneration,
        ).deliver(viewport)
    }

    private func connectToRuntimeIfNeeded(
        sessionId: String,
        token: TerminalConnectionToken,
    ) {
        guard token.isActive,
              let managed = sessions[sessionId],
              managed.token === token
        else { return }
        if managed.runtimeConnected {
            if managed.renderer.nativeSurfaceGeneration > managed.restoredSurfaceGeneration {
                refreshRendererSession(sessionId: sessionId, expectedToken: token)
            }
            return
        }
        managed.runtimeConnected = true
        connectToRuntime(sessionId: sessionId, token: token)
    }

    public var viewportOnScreen: TerminalViewport? {
        sessions.values.lazy.compactMap(\.renderer.currentViewport).first
    }

    public func renderState(for sessionId: String) -> TerminalRenderState {
        renderStateBySession[sessionId] ?? .connecting
    }

    public func resizeNote(for sessionId: String) -> String? {
        resizeNotesBySession[sessionId]
    }

    public func retryTerminal(sessionId: String) {
        _ = replaceSession(sessionId: sessionId)
    }

    public func inputError(for sessionId: String) -> String? {
        inputErrorsBySession[sessionId]
    }

    public func clearInputError(for sessionId: String) {
        inputErrorsBySession.removeValue(forKey: sessionId)
    }

    public func file(for sessionId: String) -> TerminalFile? {
        filesBySession[sessionId]
    }

    #if os(macOS)
        public func pasteFiles(_ files: [URL], sessionId: String) {
            Task { await paste(files.map(\.path), sessionId: sessionId) }
        }
    #else
        public func pasteFiles(_ items: [NSItemProvider], sessionId: String) {
            let files = items.filter { $0.pictureType != nil || $0.fileType != nil }
            let most = Int(KODOSI_PASTE_MAX_FILES)
            guard files.count <= most else {
                inputErrorsBySession[sessionId] = String(
                    localized: "Kodosi sends up to \(most) files at a time to a session of another computer.",
                    bundle: .module,
                )
                return
            }
            let words = items.filter { $0.pictureType == nil && $0.fileType == nil }
            Task {
                var said: [String] = []
                for item in words {
                    if let text = await FileCopy.words(of: item) {
                        said.append(text)
                    }
                }
                if !said.isEmpty {
                    sessions[sessionId]?.renderer.pasteText(said.joined(separator: " "))
                }
                var pictures: [Data] = []
                var copies: [URL] = []
                defer { FileCopy.remove(copies) }
                do {
                    for item in files {
                        if item.pictureType != nil {
                            try await pictures.append(FileCopy.picture(of: item))
                        } else {
                            try await copies.append(FileCopy.make(of: item))
                        }
                    }
                } catch {
                    inputErrorsBySession[sessionId] = error.localizedDescription
                    return
                }
                for picture in pictures {
                    pastePicture(picture, sessionId: sessionId)
                }
                if !copies.isEmpty {
                    await paste(copies.map(\.path), sessionId: sessionId)
                }
            }
        }
    #endif

    private func paste(_ paths: [String], sessionId: String) async {
        guard let incarnation = runtimeIncarnationsBySession[sessionId] else { return }
        do {
            _ = try await commandSink.request("session.files", [
                "sessionId": .string(sessionId),
                "expectedRuntimeIncarnationId": .string(incarnation),
                "paths": .array(paths.map(JSONValue.string)),
            ])
        } catch {
            inputErrorsBySession[sessionId] = error.localizedDescription
        }
    }

    @discardableResult
    public func pastePicture(_ picture: Data, sessionId: String) -> Task<Void, Never>? {
        guard let incarnation = runtimeIncarnationsBySession[sessionId] else { return nil }
        return Task {
            guard let ready = await AgentPicture.ready(picture) else {
                inputErrorsBySession[sessionId] = String(localized: "Kodosi cannot read this picture.", bundle: .module)
                return
            }
            do {
                let files = try await AgentPicture.write([ready])
                defer { Task.detached { AgentPicture.remove(files) } }
                _ = try await commandSink.request("session.picture", [
                    "sessionId": .string(sessionId),
                    "expectedRuntimeIncarnationId": .string(incarnation),
                    "path": .string(files[0].path),
                ])
            } catch {
                inputErrorsBySession[sessionId] = error.localizedDescription
            }
        }
    }

    public func receiveFile(_ event: RuntimeEvent) {
        guard let sessionId = event.string("sessionId"), sessions[sessionId] != nil else { return }
        let name = event.string("name")
        let total = event.uint("total") ?? 0
        switch event.string("state") {
        case "sending":
            let sent = event.uint("sent") ?? 0
            filesBySession[sessionId] = TerminalFile(name: name, sent: sent, total: total, arrived: false)
        case "sent":
            let arrived = TerminalFile(name: name, sent: total, total: total, arrived: true)
            filesBySession[sessionId] = arrived
            Task {
                try? await Task.sleep(for: .seconds(2))
                if filesBySession[sessionId] == arrived {
                    filesBySession.removeValue(forKey: sessionId)
                }
            }
        default:
            filesBySession.removeValue(forKey: sessionId)
            inputErrorsBySession[sessionId] = event.string("message")
        }
    }

    private func recordInputFailure(_ failure: TerminalInputFailure, sessionId: String) {
        inputErrorsBySession[sessionId] = failure.userMessage
        Logger.terminal.error("Terminal input failure for \(sessionId): \(failure.userMessage)")
    }
}
