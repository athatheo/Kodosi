import KodosiBridge
import SwiftUI
import WebKit

struct CanvasDocumentView: View {
    @Environment(\.theme) private var theme
    @Environment(\.self) private var environment
    @Environment(\.openURL) private var openURL
    @Environment(\.onScreen) private var onScreen
    @AppStorage(DocumentViewers.storageKey) private var viewers = DocumentViewers()
    let session: String
    let item: CanvasItem
    let view: CanvasItem.View
    let store: CanvasStore
    let pages: CanvasDocumentPages
    let otherComputer: String?
    @State private var page: CanvasDocumentPage?

    var body: some View {
        ZStack {
            if let page {
                if let failure = page.failure {
                    SessionStateCard(
                        symbol: .warning,
                        title: String(localized: "This did not load", bundle: .module),
                        message: failure,
                        working: false,
                    ) {
                        Button { page.retry() } label: { Text("Try again", bundle: .module) }.buttonStyle(.kodosi(.secondary))
                    }
                } else {
                    WebView(page.page)
                        .webViewLinkPreviews(.disabled)
                        .webViewBackForwardNavigationGestures(.disabled)
                        .webViewMagnificationGestures(.disabled)
                        .modifier(CanvasPageCover(kind: item.kind, ready: page.shown))
                        .task(id: page.joined) { await page.present() }
                }
            } else {
                CanvasLoading(kind: item.kind)
            }
        }
        .onAppear {
            if page == nil {
                page = pages.enter(item.key, in: session) {
                    CanvasDocumentPage(link: store.document(item, in: session), view: view, look: look,
                                       preferences: viewers.preferences(for: view))
                }
            }
            page?.links.open = openURL
            page?.links.otherComputer = otherComputer
            page?.restyle(look)
            page?.prefer(viewers.preferences(for: view))
            page?.watch(onScreen)
        }
        .onDisappear {
            if let page {
                page.watch(false)
                pages.leave(page, key: item.key, in: session)
            }
            page = nil
        }
        .onChange(of: onScreen) { _, onScreen in page?.watch(onScreen) }
        .onChange(of: look) { _, look in page?.restyle(look) }
        .onChange(of: viewers.preferences(for: view)) { _, preferences in page?.prefer(preferences) }
    }

    private var look: [String: String] {
        theme.look(in: environment)
    }
}

/// A `WebPage` attaches to one view at a time, so a second view of a file gets an uncached page.
@MainActor
public final class CanvasDocumentPages {
    private static let kept = Duration.seconds(300)
    private static let mostOpen = 4

    private var pages: [String: CanvasDocumentPage] = [:]
    private var held: Set<String> = []
    private var waiting: [(place: String, closing: Task<Void, Never>)] = []

    public init() {}

    fileprivate func enter(_ key: String, in session: String, open: () -> CanvasDocumentPage) -> CanvasDocumentPage {
        let place = "\(session)/\(key)"
        guard held.insert(place).inserted else { return open() }
        stopWaiting(place)
        if let page = pages[place] {
            return page
        }
        let page = open()
        pages[place] = page
        closeOldest()
        return page
    }

    public func selectedWords(of key: String, in session: String) async -> String? {
        await pages["\(session)/\(key)"]?.selectedWords()
    }

    public func closeAll() {
        for entry in waiting {
            entry.closing.cancel()
        }
        waiting.removeAll()
        held.removeAll()
        for page in pages.values {
            page.close()
        }
        pages.removeAll()
    }

    public func trimUnused() {
        let places = waiting.map(\.place)
        for place in places {
            close(place)
        }
    }

    fileprivate func leave(_ page: CanvasDocumentPage, key: String, in session: String) {
        let place = "\(session)/\(key)"
        guard pages[place] === page else {
            page.close()
            return
        }
        held.remove(place)
        if page.failure != nil {
            close(place)
            return
        }
        waiting.append((place, Task { [weak self] in
            guard await (try? Task.sleep(for: Self.kept)) != nil else { return }
            self?.close(place)
        }))
        closeOldest()
    }

    private func closeOldest() {
        while pages.count > Self.mostOpen, let oldest = waiting.first {
            close(oldest.place)
        }
    }

    private func stopWaiting(_ place: String) {
        if let index = waiting.firstIndex(where: { $0.place == place }) {
            waiting.remove(at: index).closing.cancel()
        }
    }

    private func close(_ place: String) {
        stopWaiting(place)
        pages.removeValue(forKey: place)?.close()
    }
}

@MainActor
@Observable
final class CanvasDocumentPage {
    nonisolated static let scheme = "kodosi-document"
    nonisolated static let policy = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; style-src 'self' 'unsafe-inline'; "
        + "img-src 'self' data: blob:; font-src 'self' data:; connect-src 'self'; form-action 'none'; base-uri 'none'"

    @ObservationIgnored let page: WebPage
    @ObservationIgnored let links = CanvasLinks()
    @ObservationIgnored private let link: DocumentLink
    @ObservationIgnored private let messages = PageMessages()
    @ObservationIgnored private let scripts: WKUserContentController
    @ObservationIgnored private let pause = ReloadPause()
    @ObservationIgnored private let view: CanvasItem.View
    @ObservationIgnored private var look: [String: String]
    @ObservationIgnored private var preferences: [String: Bool]
    @ObservationIgnored private var inbound: AsyncStream<Inbound>.Continuation?
    @ObservationIgnored private var tasks: [Task<Void, Never>] = []
    @ObservationIgnored private var opener: Task<Void, Never>?
    private(set) var joined = false
    private(set) var shown = false
    private(set) var failure: String?

    init(link: DocumentLink, view: CanvasItem.View, look: [String: String], preferences: [String: Bool]) {
        self.link = link
        self.view = view
        self.look = look
        self.preferences = preferences
        var configuration = WebPage.Configuration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.urlSchemeHandlers[URLScheme(Self.scheme)!] = ViewBundleHandler(folder: "DocumentViews", policy: Self.policy)
        configuration.upgradeKnownHostsToHTTPS = false
        scripts = configuration.userContentController
        scripts.add(messages, contentWorld: .page, name: "document")
        scripts.add(messages, contentWorld: .page, name: "ready")
        links.watch(scripts)
        page = WebPage(configuration: configuration, navigationDecider: DocumentNavigation(links: links))
        let (stream, inbound) = AsyncStream.makeStream(of: Inbound.self)
        self.inbound = inbound
        link.onFrame = { inbound.yield(.frame($0)) }
        link.onNews = { inbound.yield(.news($0)) }
        messages.frame = { link.send($0) }
        messages.ready = { [weak self] in self?.joined = true }
        tasks = [
            Task { [weak self] in
                for await item in stream {
                    await self?.take(item)
                }
            },
        ]
        opener = Task { [weak self] in await self?.stayOpen() }
    }

    isolated deinit {
        scripts.removeAllScriptMessageHandlers()
    }

    func restyle(_ look: [String: String]) {
        guard look != self.look else { return }
        self.look = look
        Task { _ = try? await page.callJavaScript("documentHost.restyle(look)", arguments: ["look": look], contentWorld: .page) }
    }

    func prefer(_ preferences: [String: Bool]) {
        guard preferences != self.preferences else { return }
        self.preferences = preferences
        Task {
            _ = try? await page.callJavaScript("documentHost.prefer(preferences)", arguments: ["preferences": preferences], contentWorld: .page)
        }
    }

    func selectedWords() async -> String? {
        let words = try? await page.callJavaScript("return documentHost.selection()", contentWorld: .page) as? String
        return words?.isEmpty == false ? words : nil
    }

    func close() {
        opener?.cancel()
        opener = nil
        tasks.forEach { $0.cancel() }
        tasks = []
        inbound?.finish()
        inbound = nil
        link.close()
    }

    func retry() {
        opener?.cancel()
        failure = nil
        joined = false
        shown = false
        link.close()
        opener = Task { [weak self] in await self?.stayOpen() }
    }

    func watch(_ watched: Bool) {
        pause.watch(watched)
    }

    func present() async {
        guard joined, !shown else { return }
        // The editor joined in JavaScript, before WebKit presented the new document layer.
        try? await page.waitForCanvasDrawing()
        guard !Task.isCancelled, joined else { return }
        shown = true
    }

    private func stayOpen() async {
        let start = URL(string: "\(Self.scheme)://view/index.html")!
        var failures = 0
        while !Task.isCancelled {
            do {
                for try await _ in page.load(URLRequest(url: start)) {}
                _ = try await page.callJavaScript(
                    """
                    window.documentHost = window.documentView.hosted(
                      { kind, theme, preferences, language, ready: () => webkit.messageHandlers.ready.postMessage(true) },
                      (frame) => webkit.messageHandlers.document.postMessage(frame),
                    );
                    """,
                    arguments: [
                        "kind": view.rawValue, "theme": look, "preferences": preferences,
                        "language": AppLanguage.current,
                    ],
                    contentWorld: .page,
                )
            } catch {
                joined = false
                shown = false
                failures += 1
                await pause.wait(after: failures)
                continue
            }
            do {
                try await link.open()
            } catch {
                if !Task.isCancelled {
                    failure = error.localizedDescription
                }
                return
            }
            let opened = ContinuousClock.now
            do {
                for try await _ in page.navigations {}
            } catch {}
            joined = false
            shown = false
            link.close()
            failures = opened.duration(to: .now) < ReloadPause.longest ? failures + 1 : 1
            await pause.wait(after: failures)
        }
    }

    private func take(_ item: Inbound) async {
        switch item {
        case let .frame(frame):
            let data = frame.base64EncodedString()
            _ = try? await page.callJavaScript("documentHost.deliver(data)", arguments: ["data": data], contentWorld: .page)
        case .news(.open):
            _ = try? await page.callJavaScript("documentHost.attach()", contentWorld: .page)
        case .news(.lost), .news(.closed):
            _ = try? await page.callJavaScript("documentHost.detach()", contentWorld: .page)
        }
    }
}

private enum Inbound {
    case frame(Data)
    case news(DocumentLink.News)
}

@MainActor
private final class PageMessages: NSObject, WKScriptMessageHandler {
    var frame: (Data) -> Void = { _ in }
    var ready: () -> Void = {}

    func userContentController(_: WKUserContentController, didReceive message: WKScriptMessage) {
        if message.name == "ready" {
            ready()
        } else if let text = message.body as? String, let data = Data(base64Encoded: text) {
            frame(data)
        }
    }
}

private struct DocumentNavigation: WebPage.NavigationDeciding {
    let links: CanvasLinks

    func decidePolicy(for action: WebPage.NavigationAction, preferences _: inout WebPage.NavigationPreferences) async -> WKNavigationActionPolicy {
        guard let url = action.request.url else { return .cancel }
        if url.scheme == CanvasDocumentPage.scheme {
            return .allow
        }
        if action.navigationType == .linkActivated {
            links.follow(url)
        }
        return .cancel
    }
}
