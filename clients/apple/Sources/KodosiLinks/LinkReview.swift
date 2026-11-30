import Foundation

public extension ClickedLink {
    enum Origin: Sendable {
        case terminal
        case canvas

        var trust: String {
            switch self {
            case .terminal:
                String(localized: "The link comes from terminal output. Open it only if you trust it.", bundle: .module)
            case .canvas:
                String(localized: "The link comes from a canvas. Open it only if you trust it.", bundle: .module)
            }
        }
    }
}

#if os(macOS)
    import AppKit

    @MainActor
    public extension ClickedLink {
        func review(in window: NSWindow?, from origin: Origin) {
            switch decision {
            case .open:
                return
            case let .ask(url):
                guard let window, window.attachedSheet == nil else { return }
                guard let app = NSWorkspace.shared.urlForApplication(toOpen: url) else {
                    return refuse(because: String(localized: "No app on this Mac opens this link.", bundle: .module), in: window)
                }
                let name = app.deletingPathExtension().lastPathComponent
                let alert = alert(String(localized: "Open this link in \(name)?", bundle: .module), origin.trust)
                alert.addButton(withTitle: String(localized: "Cancel", bundle: .module))
                alert.addButton(withTitle: String(localized: "Open", bundle: .module))
                alert.beginSheetModal(for: window) { response in
                    if response == .alertSecondButtonReturn {
                        NSWorkspace.shared.open(url)
                    }
                }
            case let .refuse(refusal):
                guard let window, window.attachedSheet == nil else { return }
                refuse(because: refusal.message, in: window)
            }
        }

        private func refuse(because reason: String, in window: NSWindow) {
            let alert = alert(String(localized: "Kodosi does not open this link", bundle: .module), reason)
            alert.addButton(withTitle: String(localized: "OK", bundle: .module))
            alert.addButton(withTitle: String(localized: "Copy Link", bundle: .module))
            let shown = shown
            alert.beginSheetModal(for: window) { response in
                if response == .alertSecondButtonReturn {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(shown, forType: .string)
                }
            }
        }

        /// NSAlert hyphenates long informative text, so show the exact link in a char-wrapped
        /// monospace accessory view instead.
        private func alert(_ title: String, _ text: String) -> NSAlert {
            let alert = NSAlert()
            alert.alertStyle = .warning
            alert.messageText = title
            alert.informativeText = text
            let box = NSScrollView(frame: NSRect(x: 0, y: 0, width: 320, height: 64))
            box.borderType = .bezelBorder
            box.hasVerticalScroller = true
            box.autohidesScrollers = true
            let field = NSTextView(frame: box.contentView.bounds)
            field.isEditable = false
            field.autoresizingMask = .width
            field.textContainerInset = NSSize(width: 4, height: 4)
            field.textContainer?.widthTracksTextView = true
            field.textContainer?.containerSize = NSSize(width: box.contentSize.width, height: .greatestFiniteMagnitude)
            let style = NSMutableParagraphStyle()
            style.lineBreakMode = .byCharWrapping
            field.textStorage?.setAttributedString(NSAttributedString(string: shown, attributes: [
                .font: NSFont.monospacedSystemFont(ofSize: NSFont.smallSystemFontSize, weight: .regular),
                .foregroundColor: NSColor.textColor,
                .paragraphStyle: style,
            ]))
            box.documentView = field
            alert.accessoryView = box
            return alert
        }
    }

#elseif os(iOS)
    import UIKit

    @MainActor
    public extension ClickedLink {
        func review(from root: UIViewController?, origin: Origin) {
            guard var presenter = root else { return }
            while let presented = presenter.presentedViewController {
                presenter = presented
            }
            guard !(presenter is UIAlertController) else { return }
            let alert: UIAlertController
            switch decision {
            case .open:
                return
            case let .ask(url):
                alert = UIAlertController(
                    title: String(localized: "Open this link in another app?", bundle: .module),
                    message: "\(shown)\n\n\(origin.trust)",
                    preferredStyle: .alert,
                )
                alert.addAction(UIAlertAction(title: String(localized: "Cancel", bundle: .module), style: .cancel))
                alert.addAction(UIAlertAction(title: String(localized: "Open", bundle: .module), style: .default) { _ in
                    UIApplication.shared.open(url)
                })
            case let .refuse(refusal):
                alert = UIAlertController(
                    title: String(localized: "Kodosi does not open this link", bundle: .module),
                    message: "\(refusal.message)\n\n\(shown)",
                    preferredStyle: .alert,
                )
                alert.addAction(UIAlertAction(title: String(localized: "OK", bundle: .module), style: .cancel))
                let shown = shown
                alert.addAction(UIAlertAction(title: String(localized: "Copy Link", bundle: .module), style: .default) { _ in
                    UIPasteboard.general.string = shown
                })
            }
            presenter.present(alert, animated: true)
        }
    }
#endif

@MainActor
public extension ClickedLink {
    /// Asks or explains in the window that a person works in, for a link that does not open at once.
    func reviewInKeyWindow(from origin: Origin) {
        #if os(macOS)
            review(in: NSApp.keyWindow, from: origin)
        #elseif os(iOS)
            let window = UIApplication.shared.connectedScenes.lazy.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first
            review(from: window?.rootViewController, origin: origin)
        #endif
    }
}
