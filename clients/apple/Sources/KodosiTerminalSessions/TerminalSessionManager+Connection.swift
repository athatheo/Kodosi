import Foundation
import KodosiBridge
import KodosiKit
import KodosiTerminal

extension TerminalSessionManager {
    func connectToRuntime(sessionId: String, token: TerminalConnectionToken) {
        guard let managed = sessions[sessionId], managed.token === token else { return }
        let renderer = managed.renderer
        let resizeDelivery = managed.resizeDelivery
        let controls = managed.controls
        managed.controlTask = Task(name: "Terminal controls \(sessionId)") { [weak self, token] in
            while case let .data(data)? = await controls.next() {
                guard !Task.isCancelled, token.isActive, self?.sessions[sessionId]?.token === token else { return }
                self?.handleControlFrame(data, sessionId: sessionId, token: token, resizeDelivery: resizeDelivery)
            }
        }
        let link = RuntimeLink(sessionId: sessionId, token: token)
        runtimeHandle.connectTerminal(sessionId: sessionId, connection: .init(
            subscriptionId: token.subscriptionId,
            subscriptionGeneration: token.subscriptionGeneration,
            onData: outputHandler(link, renderer: renderer),
            onControl: controlHandler(link, controls: controls, renderer: renderer),
            onCheckpoint: checkpointHandler(link, renderer: renderer),
            onConnectionFailure: connectionFailureHandler(link, resizeDelivery: resizeDelivery),
        ))
    }

    private func handleControlFrame(
        _ data: Data,
        sessionId: String,
        token: TerminalConnectionToken,
        resizeDelivery: ResizeDeliveryState,
    ) {
        TerminalControlFrames.handle(
            data,
            sessionId: sessionId,
            handlers: .init(
                onClosed: { [weak self, token, resizeDelivery] reason in
                    resizeDelivery.reset()
                    token.deactivate()
                    guard self?.sessions[sessionId]?.token === token else { return }
                    self?.renderStateBySession[sessionId] = .closed(reason)
                },
                onInvalidControl: { [weak self, token] in
                    guard token.isActive, self?.sessions[sessionId]?.token === token else { return }
                    self?.renderStateBySession[sessionId] = .failed(String(localized: """
                    Kodosi could not read this session's data. \
                    Try again to reconnect.
                    """, bundle: .module))
                },
                onFocusResult: { [weak self, token] requestId, incarnationId, accepted in
                    guard token.isActive, self?.sessions[sessionId]?.token === token else { return }
                    self?.onFocusResult(sessionId, incarnationId, requestId, accepted)
                },
                onResizeApplied: { [weak self, token] identity in
                    guard resizeDelivery.apply(identity), self?.sessions[sessionId]?.token === token else { return }
                    self?.resizeNotesBySession.removeValue(forKey: sessionId)
                },
                onResizeRejected: { [weak self, token] identity, reason in
                    guard resizeDelivery.reject(identity), let managed = self?.sessions[sessionId], managed.token === token else { return }
                    managed.reflow.cancel()
                    if let reason {
                        self?.resizeNotesBySession[sessionId] = reason
                    }
                },
                onBell: { [weak self, token] in
                    guard token.isActive, self?.sessions[sessionId]?.token === token else { return }
                    self?.beep()
                },
            ),
        )
    }
}

private struct RuntimeLink: Sendable {
    let sessionId: String
    let token: TerminalConnectionToken
}

private extension TerminalSessionManager {
    func fail(_ link: RuntimeLink, message: String) {
        guard sessions[link.sessionId]?.token === link.token else { return }
        runtimeHandle.disconnectTerminal(sessionId: link.sessionId, subscriptionId: link.token.subscriptionId,
                                         subscriptionGeneration: link.token.subscriptionGeneration)
        renderStateBySession[link.sessionId] = .failed(message)
    }

    func outputHandler(_ link: RuntimeLink, renderer: TerminalRendererSession) -> @Sendable (Data) -> Void {
        { [weak self, weak renderer] data in
            guard link.token.isActive, let renderer, !renderer.receive(data), link.token.deactivate() else { return }
            Task { @MainActor [weak self] in
                self?.fail(link, message: String(
                    localized: "This session fell behind. Try again.", bundle: .module,
                ))
            }
        }
    }

    func controlHandler(
        _ link: RuntimeLink, controls: RuntimeEventInbox, renderer: TerminalRendererSession,
    ) -> @Sendable (Data) -> Void {
        { [weak self, weak renderer] data in
            guard link.token.isActive else { return }
            if let fields = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
               fields["type"] as? String == "term.resize"
            {
                guard let renderer else { return }
                let viewport = TerminalControlFrames.hostViewport(from: fields)
                if let viewport, renderer.applyHostResize(viewport) {
                    Task { @MainActor [weak self] in
                        self?.noteHostSize(viewport, sessionId: link.sessionId, token: link.token)
                    }
                    return
                }
                guard link.token.deactivate() else { return }
                Task { @MainActor [weak self] in
                    self?.fail(link, message: viewport == nil
                        ? String(localized: "Kodosi could not read this session's data. Try again to reconnect.",
                                 bundle: .module)
                        : String(localized: "This session fell behind. Try again.", bundle: .module))
                }
                return
            }
            guard !controls.push(data), link.token.deactivate() else { return }
            controls.close()
            Task { @MainActor [weak self] in
                self?.fail(link, message: String(localized: "This session fell behind. Try again.", bundle: .module))
            }
        }
    }

    func checkpointHandler(
        _ link: RuntimeLink, renderer: TerminalRendererSession,
    ) -> TerminalSubscriptionRegistry.CheckpointHandler {
        { [weak self, weak renderer] snapshot, console, columns, rows in
            guard link.token.isActive, let renderer,
                  let generation = renderer.restoreCheckpointSynchronously(snapshot, console: console)
            else {
                return Int32(KODOSI_FFI_TERMINAL_CHECKPOINT_REJECTED)
            }
            Task { @MainActor [weak self] in
                self?.noteCheckpointRestored(
                    sessionId: link.sessionId, token: link.token, surfaceGeneration: generation, columns: columns, rows: rows,
                )
            }
            return Int32(KODOSI_FFI_OK)
        }
    }

    func connectionFailureHandler(
        _ link: RuntimeLink, resizeDelivery: ResizeDeliveryState,
    ) -> TerminalSubscriptionRegistry.ConnectionFailure {
        { [weak self] message in
            Task { @MainActor [weak self] in
                guard self?.sessions[link.sessionId]?.token === link.token, link.token.deactivate() else { return }
                resizeDelivery.reset()
                self?.renderStateBySession[link.sessionId] = .failed(message)
            }
        }
    }
}
