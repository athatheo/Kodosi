#if os(macOS)
    import AppKit
#else
    import UIKit
#endif
import KodosiBridge
import SwiftUI
import WebKit

@MainActor
@Observable
final class NotesPage {
    nonisolated static let scheme = "kodosi-notes"

    private enum Call {
        case deliver(String)
        case show
        case hide
        case reopen
        case restyle([String: String])
        case rescale(Double)
    }

    // A page in a window of its own stays until the person closes the window.
    #if os(macOS)
        private static let lowers = false
    #else
        private static let lowers = true
    #endif

    private static let boot = """
    window.notesHost = window.notesView.hosted(
      {
        theme, language, scale,
        ready: () => webkit.messageHandlers.ready.postMessage(true),
        close: lowers ? () => webkit.messageHandlers.close.postMessage(true) : undefined,
        copy: (text) => webkit.messageHandlers.copy.postMessage(text),
        sendPrompt: promptLabel ? {
          label: promptLabel, choose: (text) => webkit.messageHandlers.prompt.postMessage(text),
        } : undefined,
      },
      (frame) => webkit.messageHandlers.notes.postMessage(frame),
    );
    """

    @ObservationIgnored let page: WebPage
    @ObservationIgnored private let messages = NotesMessages()
    @ObservationIgnored private let scripts: WKUserContentController
    @ObservationIgnored private let pause = ReloadPause()
    @ObservationIgnored private var look: [String: String]
    @ObservationIgnored private var scale: Double
    @ObservationIgnored private var calls: AsyncStream<Call>.Continuation?
    @ObservationIgnored private var tasks: [Task<Void, Never>] = []
    @ObservationIgnored private var booted = false
    private(set) var ready = false
    #if os(macOS)
        var choosePrompt: ((String) -> Void)? {
            get { messages.choosePrompt }
            set { messages.choosePrompt = newValue }
        }
    #endif

    init(look: [String: String], scale: Double, post: @escaping (String) -> Void, close: @escaping () -> Void) {
        self.look = look
        self.scale = scale
        var configuration = WebPage.Configuration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.urlSchemeHandlers[URLScheme(Self.scheme)!] = ViewBundleHandler(folder: "NotesViews")
        configuration.upgradeKnownHostsToHTTPS = false
        scripts = configuration.userContentController
        for name in NotesMessages.names {
            scripts.add(messages, contentWorld: .page, name: name)
        }
        page = WebPage(configuration: configuration, navigationDecider: NotesNavigation())
        let (stream, calls) = AsyncStream.makeStream(of: Call.self)
        self.calls = calls
        messages.frame = post
        messages.close = close
        messages.ready = { [weak self] in self?.ready = true }
        tasks = [
            Task { [weak self] in
                for await call in stream {
                    await self?.make(call)
                }
            },
            Task { [weak self] in await self?.stayOpen() },
        ]
    }

    isolated deinit {
        scripts.removeAllScriptMessageHandlers()
    }

    func deliver(_ frame: String) {
        ask(.deliver(frame))
    }

    func show() {
        guard !pause.watched else { return }
        pause.watch(true)
        ask(.show)
    }

    func hide() {
        guard pause.watched else { return }
        pause.watch(false)
        ask(.hide)
    }

    func reopen() {
        if pause.watched {
            ask(.reopen)
        }
    }

    func restyle(_ look: [String: String]) {
        guard look != self.look else { return }
        self.look = look
        ask(.restyle(look))
    }

    func rescale(_ scale: Double) {
        guard scale != self.scale else { return }
        self.scale = scale
        ask(.rescale(scale))
    }

    func close() {
        tasks.forEach { $0.cancel() }
        tasks = []
        calls?.finish()
        calls = nil
    }

    private func ask(_ call: Call) {
        if booted {
            calls?.yield(call)
        }
    }

    private func make(_ call: Call) async {
        switch call {
        case let .deliver(frame):
            _ = try? await page.callJavaScript("notesHost.deliver(frame)", arguments: ["frame": frame], contentWorld: .page)
        case .show:
            _ = try? await page.callJavaScript("notesHost.show()", contentWorld: .page)
        case .hide:
            _ = try? await page.callJavaScript("notesHost.hide()", contentWorld: .page)
        case .reopen:
            _ = try? await page.callJavaScript("notesHost.reopen()", contentWorld: .page)
        case let .restyle(look):
            _ = try? await page.callJavaScript("notesHost.restyle(look)", arguments: ["look": look], contentWorld: .page)
        case let .rescale(scale):
            _ = try? await page.callJavaScript("notesHost.rescale(scale)", arguments: ["scale": scale], contentWorld: .page)
        }
    }

    private func stayOpen() async {
        let start = URL(string: "\(Self.scheme)://view/index.html")!
        #if os(macOS)
            let promptLabel = String(localized: "Send prompt to…", bundle: .module)
        #else
            let promptLabel = ""
        #endif
        var failures = 0
        while !Task.isCancelled {
            do {
                for try await _ in page.load(URLRequest(url: start)) {}
                _ = try await page.callJavaScript(
                    Self.boot,
                    arguments: ["theme": look, "language": AppLanguage.current, "scale": scale, "lowers": Self.lowers, "promptLabel": promptLabel],
                    contentWorld: .page,
                )
            } catch {
                failures += 1
                await pause.wait(after: failures)
                continue
            }
            booted = true
            if pause.watched {
                calls?.yield(.show)
            }
            let opened = ContinuousClock.now
            do {
                for try await _ in page.navigations {}
            } catch {}
            booted = false
            ready = false
            failures = opened.duration(to: .now) < ReloadPause.longest ? failures + 1 : 1
            await pause.wait(after: failures)
        }
    }
}

@MainActor
private final class NotesMessages: NSObject, WKScriptMessageHandler {
    #if os(macOS)
        static let names = ["notes", "ready", "close", "copy", "prompt"]
        var choosePrompt: ((String) -> Void)?
    #else
        static let names = ["notes", "ready", "close", "copy"]
    #endif

    var frame: (String) -> Void = { _ in }
    var ready: () -> Void = {}
    var close: () -> Void = {}

    func userContentController(_: WKUserContentController, didReceive message: WKScriptMessage) {
        let text = message.body as? String
        switch message.name {
        case "ready":
            ready()
        case "close":
            close()
        case "copy":
            if let text {
                copy(text)
            }
        #if os(macOS)
            case "prompt":
                if message.frameInfo.isMainFrame, let text, !text.isEmpty {
                    choosePrompt?(text)
                }
        #endif
        default:
            if let text {
                frame(text)
            }
        }
    }

    private func copy(_ text: String) {
        #if os(macOS)
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(text, forType: .string)
        #else
            UIPasteboard.general.string = text
        #endif
    }
}

private struct NotesNavigation: WebPage.NavigationDeciding {
    func decidePolicy(for action: WebPage.NavigationAction, preferences _: inout WebPage.NavigationPreferences) async -> WKNavigationActionPolicy {
        action.request.url?.scheme == NotesPage.scheme ? .allow : .cancel
    }
}

#if os(macOS)
    extension NSView {
        var notesWebView: WKWebView? {
            if let view = self as? WKWebView, view.url?.scheme == NotesPage.scheme {
                return view
            }
            for subview in subviews {
                if let found = subview.notesWebView {
                    return found
                }
            }
            return nil
        }
    }
#endif
