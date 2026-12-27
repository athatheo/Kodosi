import KodosiBridge
import KodosiLinks
import SwiftUI
import WebKit

struct CanvasDocumentView: View {
    @Environment(\.theme) private var theme
    @Environment(\.self) private var environment
    @Environment(\.onScreen) private var onScreen
    #if os(iOS)
        @Environment(\.scenePhase) private var scenePhase
    #endif
    @AppStorage(DocumentViewers.storageKey) private var viewers = DocumentViewers()
    let thing: MarkedThing
    let item: CanvasItem
    let view: CanvasItem.View
    let pages: CanvasDocumentPages
    let links: SessionLinks
    @State private var page: CanvasDocumentPage?

    var body: some View {
        ZStack {
            if let page {
                if let failure = page.failure {
                    CanvasFailure(message: failure, retry: page.retry)
                } else {
                    WebView(page.page)
                        .webViewLinkPreviews(.disabled)
                        .webViewBackForwardNavigationGestures(.disabled)
                        .webViewMagnificationGestures(.disabled)
                        .modifier(CanvasPageCover(kind: item.kind, ready: page.shown))
                        .marked(thing, by: page, ready: page.shown, typing: page.typing.on)
                        .task(id: page.ready) { await page.present() }
                }
            } else {
                CanvasLoading(kind: item.kind)
            }
        }
        .onAppear {
            if page == nil {
                page = pages.enter(item.key, in: session) {
                    CanvasDocumentPage(link: thing.store.document(item, in: session), view: view, look: look,
                                       preferences: viewers.preferences(for: view))
                }
            }
            page?.revision = item.revision
            page?.links.open = { links.follow($0, from: .canvas) }
            page?.restyle(look)
            page?.prefer(viewers.preferences(for: view))
            page?.watch(onScreen)
        }
        .onDisappear {
            if let page {
                page.watch(false)
                pages.leave(page)
            }
            page = nil
        }
        .onChange(of: onScreen) { _, onScreen in page?.watch(onScreen) }
        .onChange(of: item.revision) { _, revision in page?.revision = revision }
        #if os(iOS)
            // When someone swipes the app away, background can come too late to commit a cell.
            .onChange(of: scenePhase) { before, _ in if before == .active { page?.leave() } }
        #endif
            .onChange(of: look) { _, look in page?.restyle(look) }
            .onChange(of: viewers.preferences(for: view)) { _, preferences in page?.prefer(preferences) }
    }

    private var session: String {
        thing.session.id
    }

    private var look: [String: String] {
        theme.look(in: environment)
    }
}

@MainActor
public final class CanvasDocumentPages {
    private static let kept = Duration.seconds(300)
    private static let mostOpen = 4

    private struct Entry {
        let session: String
        let key: String
        let page: CanvasDocumentPage
        var closing: Task<Void, Never>?
    }

    /// An entry is either in use or waiting to close, oldest idle page first.
    private var pages: [Entry] = []
    private var sessions: Set<String>?

    public init() {}

    isolated deinit { closeAll() }

    fileprivate func enter(_ key: String, in session: String, open: () -> CanvasDocumentPage) -> CanvasDocumentPage {
        if let index = pages.lastIndex(where: { $0.session == session && $0.key == key && $0.closing != nil }) {
            var entry = pages.remove(at: index)
            entry.closing?.cancel()
            entry.closing = nil
            pages.append(entry)
            return entry.page
        }
        let page = open()
        pages.append(Entry(session: session, key: key, page: page))
        closeOldest()
        return page
    }

    public func selectedWords(of key: String, in session: String) async -> String? {
        await pages.last { $0.session == session && $0.key == key && $0.closing == nil }?.page.selectedWords()
    }

    public func keep(_ sessions: Set<String>) {
        let previous = self.sessions
        self.sessions = sessions
        close { $0.closing != nil && !sessions.contains($0.session) }
        // The runtime retires a missing session's pipe even if SwiftUI keeps the editor mounted.
        if let previous {
            for entry in pages where sessions.contains(entry.session) && !previous.contains(entry.session) {
                entry.page.retry()
            }
        }
    }

    public func closeAll() {
        close { _ in true }
    }

    /// The files have all that was typed once this is over.
    public func save() async {
        let saving = pages.map { entry in Task { await entry.page.wait(for: "documentHost.leave()") } }
        for page in saving {
            await page.value
        }
    }

    public func trimUnused() {
        close { $0.closing != nil }
    }

    fileprivate func leave(_ page: CanvasDocumentPage) {
        page.leave()
        guard let index = pages.firstIndex(where: { $0.page === page }) else {
            page.close()
            return
        }
        var entry = pages.remove(at: index)
        guard page.failure == nil, sessions?.contains(entry.session) != false else {
            page.close()
            return
        }
        entry.closing = Task { [weak self, weak page] in
            try? await Task.sleep(for: Self.kept)
            guard !Task.isCancelled else { return }
            self?.close { $0.page === page }
        }
        pages.append(entry)
        closeOldest()
    }

    private func closeOldest() {
        while pages.count > Self.mostOpen, let oldest = pages.first(where: { $0.closing != nil }) {
            close { $0.page === oldest.page }
        }
    }

    private func close(where remove: (Entry) -> Bool) {
        pages.removeAll {
            guard remove($0) else { return false }
            $0.closing?.cancel()
            $0.page.close()
            return true
        }
    }
}

@MainActor
@Observable
final class CanvasDocumentPage: HostedPage {
    @ObservationIgnored let links: CanvasLinks
    let typing: PageTyping
    /// The version of the file that the canvas knows.
    @ObservationIgnored var revision: UInt64 = 0
    @ObservationIgnored private let link: PipeLink
    @ObservationIgnored private let view: CanvasItem.View
    @ObservationIgnored private var preferences: [String: Bool]
    private(set) var shown = false
    private(set) var failure: String?

    init(link: PipeLink, view: CanvasItem.View, look: [String: String], preferences: [String: Bool]) {
        self.link = link
        self.view = view
        self.preferences = preferences
        links = CanvasLinks()
        typing = PageTyping()
        super.init(.document, look: look, links: links, typing: typing)
        link.onFrame = { [weak self] in self?.call("deliver(data)", ["data": $0.base64EncodedString()]) }
        link.onNews = { [weak self] news in
            MainActor.assumeIsolated { self?.hear(news) }
        }
    }

    private func hear(_ news: PipeLink.News) {
        call(news == .open ? "attach()" : "detach()")
        if news == .closed(failed: true) {
            failure = RuntimeError.unavailable.localizedDescription
        }
    }

    override var options: (script: String, values: [String: any Sendable]) {
        ("kind, preferences", ["kind": view.rawValue, "preferences": preferences])
    }

    override func hear(_ type: String, _ data: Any?) {
        if type == "frame", let text = data as? String, let frame = Data(base64Encoded: text) {
            link.send(frame)
        }
    }

    override func opened() {
        retry()
    }

    override func stopped() {
        shown = false
        link.close()
    }

    override func close() {
        super.close()
        link.close()
    }

    func prefer(_ preferences: [String: Bool]) {
        guard preferences != self.preferences else { return }
        self.preferences = preferences
        call("prefer(preferences)", ["preferences": preferences])
    }

    func selectedWords() async -> String? {
        let words = try? await page.callJavaScript("return documentHost.selection()", contentWorld: .page) as? String
        return words?.isEmpty == false ? words : nil
    }

    /// What is being typed counts once its page is left.
    func leave() {
        call("leave()")
    }

    func retry() {
        guard isHosted else { return }
        failure = nil
        Task {
            do { try await link.open() }
            catch { failure = error.localizedDescription }
        }
    }

    func present() async {
        guard ready, !shown else { return }
        try? await page.waitForCanvasDrawing()
        guard !Task.isCancelled, ready else { return }
        shown = true
    }
}

/// A document is one view for those who draw on it, below its own bar. It goes on under them.
extension CanvasDocumentPage: MarksCamera {
    func top() async -> CGFloat {
        await (try? page.callJavaScript("return documentHost.top()", contentWorld: .page) as? Double) ?? 0
    }

    func see(from left: CGFloat) async throws -> (place: MarkedPlace, still: CanvasStill) {
        // What the person typed last is in the picture, and no caret.
        await wait(for: "documentHost.leave()")
        let size = "document.activeElement?.blur(); return [innerWidth, innerHeight]"
        guard let view = try await page.callJavaScript(size, contentWorld: .page) as? [Double], view.count == 2 else { throw CanvasError.unreadable }
        let top = await top()
        let file = CGRect(x: left, y: top, width: view[0], height: view[1] - top)
        return try await (MarkedPlace(shows: .revision(revision), size: file.size), CanvasStill(data: page.still(of: file)))
    }
}
