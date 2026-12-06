#if os(macOS)
    import AppKit
#else
    import UIKit
#endif
import KodosiBridge
import KodosiLinks
import SwiftUI
import Synchronization
import WebKit

public struct CanvasAsk {
    public let title: String
    public let agent: AgentKind?
    public let send: (String?) -> Void

    public init(title: String, agent: AgentKind?, send: @escaping (String?) -> Void) {
        self.title = title
        self.agent = agent
        self.send = send
    }
}

public struct CanvasPageView: View {
    @Environment(\.openURL) private var openURL
    @Environment(\.theme) private var theme
    let key: String
    let frames: CanvasFrames
    let content: Data?
    let revision: UInt64
    let otherComputer: String?
    let ask: CanvasAsk?
    @State private var frame: CanvasFrame?

    public init(key: String, frames: CanvasFrames, content: Data?, revision: UInt64, otherComputer: String?, ask: CanvasAsk? = nil) {
        self.key = key
        self.frames = frames
        self.content = content
        self.revision = revision
        self.otherComputer = otherComputer
        self.ask = ask
    }

    public var body: some View {
        ZStack {
            if let frame {
                WebView(frame.page)
                    .webViewLinkPreviews(.disabled)
                    .webViewBackForwardNavigationGestures(.disabled)
                    .overlay { selectionKey(frame) }
            }
        }
        .modifier(CanvasPageCover(kind: .page, ready: content != nil && frame?.revision == revision))
        .task(id: content == nil ? nil : revision) {
            guard !Task.isCancelled else { return }
            let frame = frame ?? CanvasFrame()
            self.frame = frame
            frames.hold(frame, for: key)
            guard let content else { return }
            frame.links.open = openURL
            frame.links.otherComputer = otherComputer
            await frame.show(content, revision: revision)
        }
        .onDisappear {
            if let frame {
                frames.release(frame, for: key)
            }
            frame = nil
        }
    }

    private func selectionKey(_ frame: CanvasFrame) -> some View {
        GeometryReader { geometry in
            if let ask, let selection = frame.selection {
                AskKey(ask: ask) {
                    ask.send(selection.words)
                    frame.clearSelection()
                }
                .fixedSize()
                .position(x: min(max(selection.rect.midX, 130), max(130, geometry.size.width - 130)), y: Self.place(of: selection.rect))
                .transition(.scale(scale: 0.92, anchor: .bottom).combined(with: .opacity))
            }
        }
        .animation(theme.motion.snappy, value: frame.selection)
    }

    private static func place(of words: CGRect) -> CGFloat {
        #if os(iOS)
            words.maxY + 26
        #else
            max(18, words.minY - 20)
        #endif
    }
}

struct CanvasPageCover: ViewModifier {
    @Environment(\.theme) private var theme
    let kind: CanvasItem.Kind
    let ready: Bool

    func body(content: Content) -> some View {
        content
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .allowsHitTesting(ready)
            .accessibilityHidden(!ready)
            .overlay {
                ZStack {
                    if !ready {
                        CanvasLoading(kind: kind).background(theme.colors.sheet)
                            .transition(.asymmetric(insertion: .identity, removal: .opacity))
                    }
                }
                .animation(ready ? theme.motion.fade : nil, value: ready)
            }
    }
}

private struct AskKey: View {
    @Environment(\.theme) private var theme
    let ask: CanvasAsk
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 7) {
                if let agent = ask.agent {
                    AgentMark(kind: agent, size: 16)
                } else {
                    DosiFace(mood: .resting, size: 16)
                }
                Text(ask.title).appTextStyle(.footnote).fontWeight(.semibold).foregroundStyle(theme.colors.accentStrong)
            }
            .padding(.leading, 6).padding(.trailing, 12).frame(height: 30)
            .raisedCapsule(fill: theme.colors.lifted, elevation: .lifted)
            .contentShape(Capsule())
        }
        .buttonStyle(PressScaleStyle())
        .accessibilityIdentifier("canvas.page.ask")
    }
}

public struct CanvasSelection: Equatable, Sendable {
    public let words: String
    public let rect: CGRect
}

@MainActor
public final class CanvasFrames {
    private var frames: [String: CanvasFrame] = [:]

    public init() {}

    fileprivate func hold(_ frame: CanvasFrame, for key: String) {
        frames[key] = frame
    }

    fileprivate func release(_ frame: CanvasFrame, for key: String) {
        if frames[key] === frame {
            frames.removeValue(forKey: key)
        }
    }

    public func selectedWords(of key: String) async -> String? {
        await frames[key]?.selectedWords()
    }
}

@MainActor
@Observable
final class CanvasFrame {
    nonisolated static let scheme = "kodosi-canvas"
    nonisolated static let policy = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; "
        + "font-src data:; media-src data: blob:; form-action 'none'; base-uri 'none'"
    nonisolated static let world = "kodosi"
    nonisolated static let watch = """
    (() => {
      let held = false, asked = false;
      const tell = () => {
        asked = false;
        const selection = getSelection();
        const words = !held && selection && !selection.isCollapsed ? selection.toString().trim().slice(0, 2000) : "";
        let rect = null;
        if (words && selection.rangeCount) {
          const box = selection.getRangeAt(0).getBoundingClientRect();
          rect = { x: box.left, y: box.top, width: box.width, height: box.height };
        }
        webkit.messageHandlers.selection.postMessage({ words, rect });
      };
      const soon = () => { if (!asked) { asked = true; requestAnimationFrame(tell); } };
      document.addEventListener("selectionchange", soon);
      addEventListener("mousedown", () => { held = true; soon(); }, true);
      addEventListener("mouseup", () => { held = false; soon(); }, true);
      addEventListener("scroll", soon, { capture: true, passive: true });
      addEventListener("resize", soon);
    })();
    """

    @ObservationIgnored let page: WebPage
    @ObservationIgnored let links = CanvasLinks()
    private(set) var selection: CanvasSelection?
    private(set) var revision: UInt64?
    @ObservationIgnored private let document = CanvasDocument()
    @ObservationIgnored private let watcher = SelectionWatcher()
    @ObservationIgnored private let scripts: WKUserContentController
    @ObservationIgnored private var shown = 0
    @ObservationIgnored private var loaded = 0
    /// Where the person reads, as x, y and whether at the end.
    @ObservationIgnored private var place: [Double]?

    init() {
        var configuration = WebPage.Configuration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.urlSchemeHandlers[URLScheme(Self.scheme)!] = CanvasSchemeHandler(document: document)
        configuration.upgradeKnownHostsToHTTPS = false
        let world = WKContentWorld.world(name: Self.world)
        scripts = configuration.userContentController
        scripts.addUserScript(WKUserScript(source: Self.watch, injectionTime: .atDocumentEnd, forMainFrameOnly: true, in: world))
        scripts.add(watcher, contentWorld: world, name: "selection")
        links.watch(scripts)
        page = WebPage(configuration: configuration, navigationDecider: CanvasNavigation(links: links))
        watcher.seen = { [weak self] selection in
            if self?.selection != selection {
                self?.selection = selection
            }
        }
    }

    isolated deinit {
        scripts.removeAllScriptMessageHandlers()
    }

    /// A page that a newer content stopped while it loaded keeps the place of the last whole page.
    func show(_ content: Data, revision: UInt64) async {
        let remembersPlace = self.revision != nil && loaded == shown
        shown += 1
        let showing = shown
        if remembersPlace {
            let previous = try? await page.callJavaScript(
                "return [scrollX, scrollY, innerHeight + scrollY >= document.documentElement.scrollHeight - 8 ? 1 : 0]",
                contentWorld: .defaultClient,
            ) as? [Double]
            guard !Task.isCancelled, showing == shown else { return }
            place = previous
        }
        selection = nil
        let url = document.publish(content, as: shown)
        do {
            for try await _ in page.load(URLRequest(url: url)) {}
        } catch { return }
        guard !Task.isCancelled, showing == shown else { return }
        if let place, place.count == 3 {
            let end = place[2] > 0 ? "document.documentElement.scrollHeight" : "y"
            _ = try? await page.callJavaScript("scrollTo(x, \(end))", arguments: ["x": place[0], "y": place[1]], contentWorld: .defaultClient)
        }
        if showing > 1 {
            // A finished navigation can still be presenting pixels from the previous revision.
            do { try await page.waitForCanvasDrawing() } catch { return }
        }
        guard !Task.isCancelled, showing == shown else { return }
        loaded = showing
        self.revision = revision
    }

    func selectedWords() async -> String? {
        try? await page.callJavaScript("return getSelection().toString()", contentWorld: .defaultClient) as? String
    }

    func clearSelection() {
        selection = nil
        Task { _ = try? await page.callJavaScript("getSelection().removeAllRanges()", contentWorld: .defaultClient) }
    }
}

extension WebPage {
    func waitForCanvasDrawing() async throws {
        _ = try await exported(as: .image(region: .rect(CGRect(x: 0, y: 0, width: 1, height: 1)),
                                          snapshotWidth: 1, afterScreenUpdates: true))
    }
}

@MainActor
private final class SelectionWatcher: NSObject, WKScriptMessageHandler {
    var seen: (CanvasSelection?) -> Void = { _ in }

    func userContentController(_: WKUserContentController, didReceive message: WKScriptMessage) {
        guard let body = message.body as? [String: Any] else { return }
        let words = body["words"] as? String ?? ""
        guard !words.isEmpty, let rect = body["rect"] as? [String: Any],
              let x = (rect["x"] as? NSNumber)?.doubleValue, let y = (rect["y"] as? NSNumber)?.doubleValue,
              let width = (rect["width"] as? NSNumber)?.doubleValue, let height = (rect["height"] as? NSNumber)?.doubleValue
        else {
            seen(nil)
            return
        }
        seen(CanvasSelection(words: words, rect: CGRect(x: x, y: y, width: width, height: height)))
    }
}

/// Navigation delegates see script clicks as user clicks, so links need a trusted gesture.
@MainActor
final class CanvasLinks: NSObject, WKScriptMessageHandler {
    private static let gestures = """
    (() => {
      if (window === top) {
        webkit.messageHandlers.gesture.postMessage(false);
      }
      const seen = (event) => {
        if (event.isTrusted && !(event.type === "keydown" && event.key === "Escape")) {
          webkit.messageHandlers.gesture.postMessage(true);
        }
      };
      for (const type of ["keydown", "mousedown", "pointerup", "click"]) {
        addEventListener(type, seen, true);
      }
    })();
    """
    private static let gestureLasts = Duration.seconds(5)

    var open = OpenURLAction { _ in .discarded }
    var otherComputer: String?
    var decide: (String, String?) -> ClickedLink = { ClickedLink($0, otherComputer: $1) }
    var review: (ClickedLink) -> Void = { link in
        link.reviewInKeyWindow(from: .canvas)
    }

    private var gesture: ContinuousClock.Instant?

    func watch(_ controller: WKUserContentController) {
        let world = WKContentWorld.world(name: CanvasFrame.world)
        controller.addUserScript(WKUserScript(source: Self.gestures, injectionTime: .atDocumentStart, forMainFrameOnly: false, in: world))
        controller.add(self, contentWorld: world, name: "gesture")
    }

    func userContentController(_: WKUserContentController, didReceive message: WKScriptMessage) {
        gesture = message.body as? Bool == true ? .now : nil
    }

    func follow(_ url: URL) {
        guard let gesture, gesture.duration(to: .now) < Self.gestureLasts else { return }
        self.gesture = nil
        let link = decide(url.absoluteString, otherComputer)
        switch link.decision {
        case let .open(target):
            open(target)
        case .ask, .refuse:
            review(link)
        }
    }
}

final class CanvasDocument: Sendable {
    private let current = Mutex<(number: Int, content: Data)>((0, Data()))

    func publish(_ content: Data, as number: Int) -> URL {
        current.withLock { $0 = (number, content) }
        return URL(string: "\(CanvasFrame.scheme)://page/\(number)")!
    }

    func content(for url: URL) -> Data? {
        current.withLock { url.host() == "page" && url.path() == "/\($0.number)" ? $0.content : nil }
    }
}

struct CanvasSchemeHandler: URLSchemeHandler {
    let document: CanvasDocument

    func reply(for request: URLRequest) -> AsyncThrowingStream<URLSchemeTaskResult, any Error> {
        AsyncThrowingStream { continuation in
            guard let url = request.url, let content = document.content(for: url),
                  let response = HTTPURLResponse(url: url, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: [
                      "Content-Type": "text/html; charset=utf-8",
                      "Content-Security-Policy": CanvasFrame.policy,
                      "Cache-Control": "no-store",
                  ])
            else {
                continuation.finish(throwing: URLError(.resourceUnavailable))
                return
            }
            continuation.yield(.response(response))
            continuation.yield(.data(content))
            continuation.finish()
        }
    }
}

struct CanvasNavigation: WebPage.NavigationDeciding {
    let links: CanvasLinks

    func decidePolicy(for action: WebPage.NavigationAction, preferences _: inout WebPage.NavigationPreferences) async -> WKNavigationActionPolicy {
        guard let url = action.request.url else { return .cancel }
        if url.scheme == CanvasFrame.scheme || url.absoluteString == "about:blank" || url.absoluteString == "about:srcdoc" {
            return action.shouldPerformDownload ? .cancel : .allow
        }
        if action.navigationType == .linkActivated {
            links.follow(url)
        }
        return .cancel
    }
}
