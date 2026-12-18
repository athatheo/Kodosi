import Foundation
import GhosttyKit
import Synchronization

enum TerminalActionSnapshot: Sendable {
    case cellSize(width: UInt32, height: UInt32)
    case openURL(kind: TerminalOpenURLKind, url: String)
    case mouseOverLink(String?)
    case selectionChanged
    case mouseShape(ghostty_action_mouse_shape_e)
    case mouseVisibility(visible: Bool)
}

@MainActor
final class TerminalCallbackBridge {
    private struct Target: @unchecked Sendable {
        weak var session: InMemoryTerminalSession?
        var rawSurface: ghostty_surface_t?
        var hasFocus = false
    }

    private nonisolated let target = Mutex(Target())
    weak var delegate: (any TerminalSurfaceViewDelegate)?
    nonisolated var rawSurface: ghostty_surface_t? {
        target.withLock { $0 }.rawSurface
    }
    nonisolated var hasFocus: Bool {
        get { target.withLock { $0.hasFocus } }
        set { target.withLock { $0.hasFocus = newValue } }
    }
    nonisolated var currentSession: InMemoryTerminalSession? {
        let current = target.withLock { $0 }
        guard let session = current.session, session.shows(current.rawSurface) else { return nil }
        return session
    }
    var onCellSizeChange: ((UInt32, UInt32) -> Void)?
    var onSelectionChanged: (() -> Void)?
    var onMouseShapeChange: ((ghostty_action_mouse_shape_e) -> Void)?
    var onMouseVisibilityChange: ((Bool) -> Void)?
    var surfaceConfig: GhosttyConfig?
    var hoverLink: String?
    private var droppedPaste: DroppedPaste?

    private enum DroppedPaste {
        case pasting
        case declined
    }

    init(delegate: (any TerminalSurfaceViewDelegate)? = nil) {
        self.delegate = delegate
    }

    func attach(_ surface: ghostty_surface_t, to session: InMemoryTerminalSession) {
        target.withLock {
            $0.rawSurface = surface
            $0.session = session
        }
    }

    func detach() {
        target.withLock { $0 = Target() }
        delegate = nil
    }

    func pasteDropped(_ paste: () -> Void) -> Bool {
        droppedPaste = .pasting
        defer { droppedPaste = nil }
        paste()
        return droppedPaste == .pasting
    }

    func declineDroppedPaste() -> Bool {
        guard droppedPaste != nil else { return false }
        droppedPaste = .declined
        return true
    }

    func pasteFiles(_ files: TerminalFiles) {
        guard currentSession != nil else { return }
        (delegate as? any TerminalSurfacePasteDelegate)?.terminalDidPasteFiles(files)
    }

    func pastePicture(_ picture: Data) {
        guard currentSession != nil else { return }
        (delegate as? any TerminalSurfacePasteDelegate)?.terminalDidPastePicture(picture)
    }

    func askToShareClipboard() {
        guard hasFocus, currentSession != nil, let delegate = delegate as? any TerminalSurfaceClipboardReadDelegate else { return }
        delegate.terminalDidRequestClipboardRead { [weak self] allowed in
            // OSC 52 queries wait for a reply, so a denial sends an empty one.
            self?.currentSession?.sendInput(
                terminalClipboardReport(allowed ? TerminalPasteboardContent.plainText() ?? "" : "")
            )
        }
    }

    func handleAction(_ action: TerminalActionSnapshot) {
        guard currentSession != nil else { return }
        switch action {
        case let .cellSize(width, height):
            TerminalDebugLog.log(
                .actions,
                "callback action=cell_size width=\(width) height=\(height)"
            )
            onCellSizeChange?(width, height)

        case let .openURL(kind, url):
            TerminalDebugLog.log(
                .actions,
                "callback action=open_url kind=\(kind) url=\(TerminalDebugLog.describe(url))"
            )
            (delegate as? any TerminalSurfaceOpenURLDelegate)?
                .terminalDidRequestOpenURL(url, kind: kind)

        case let .mouseOverLink(url):
            TerminalDebugLog.log(
                .actions,
                "callback action=mouse_over_link url=\(url.map { TerminalDebugLog.describe($0) } ?? "nil")"
            )

        case .selectionChanged:
            TerminalDebugLog.log(.actions, "callback action=selection_changed")
            onSelectionChanged?()

        case let .mouseShape(shape):
            TerminalDebugLog.log(.actions, "callback action=mouse_shape shape=\(shape.rawValue)")
            onMouseShapeChange?(shape)

        case let .mouseVisibility(visible):
            TerminalDebugLog.log(.actions, "callback action=mouse_visibility visible=\(visible)")
            onMouseVisibilityChange?(visible)
        }
    }
}
