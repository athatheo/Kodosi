import Foundation
import GhosttyKit

@MainActor
public protocol TerminalSurfaceViewDelegate: AnyObject {}

@MainActor
public protocol TerminalSurfaceGridResizeDelegate: TerminalSurfaceViewDelegate {
    func terminalDidResize(_ size: TerminalGridMetrics)
}

public enum TerminalOpenURLKind: Sendable {
    case unknown
    case text
    case html

    init(_ raw: ghostty_action_open_url_kind_e) {
        switch raw {
        case GHOSTTY_ACTION_OPEN_URL_KIND_TEXT: self = .text
        case GHOSTTY_ACTION_OPEN_URL_KIND_HTML: self = .html
        default: self = .unknown
        }
    }
}

@MainActor
public protocol TerminalSurfaceOpenURLDelegate: TerminalSurfaceViewDelegate {
    func terminalDidRequestOpenURL(_ url: String, kind: TerminalOpenURLKind)
}

@MainActor
public protocol TerminalSurfaceClipboardReadDelegate: TerminalSurfaceViewDelegate {
    func terminalDidRequestClipboardRead(_ answer: @escaping @MainActor (Bool) -> Void)
}

#if os(macOS)
/// Files that a person pastes or drops into a terminal: files of this computer.
public typealias TerminalFiles = [URL]
#elseif os(iOS)
/// What a person pastes or drops into a terminal that the terminal does not take as words itself:
/// files and pictures, and dropped words or links, which the app reads from their providers.
public typealias TerminalFiles = [NSItemProvider]
#endif

/// Takes the pastes that are no words, which the terminal does not handle itself: files, and a
/// picture with no words.
@MainActor
public protocol TerminalSurfacePasteDelegate: TerminalSurfaceViewDelegate {
    func terminalDidPasteFiles(_ files: TerminalFiles)
    func terminalDidPastePicture(_ picture: Data)
}

@MainActor
public protocol TerminalSurfaceLifecycleDelegate: TerminalSurfaceViewDelegate {
    func terminalDidAttachSurface(_ surface: TerminalSurface)
    func terminalDidDetachSurface()
}
