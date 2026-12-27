#if os(macOS)
    import AppKit
    import Foundation
    import KodosiBridge
    import SwiftUI
    import WebKit

    private extension HostedPage.Kind {
        static let code = HostedPage.Kind(name: "code", folder: "CodeViews", isSealed: true)
    }

    public extension CanvasCodeSession {
        /// Find belongs to the code editor while it has the keyboard.
        static func hasKeys(in window: NSWindow?) -> Bool {
            var view = window?.firstResponder as? NSView
            while let current = view {
                if let web = current as? WKWebView { return web.url?.scheme == HostedPage.Kind.code.scheme }
                view = current.superview
            }
            return false
        }
    }

    /// The canvas header, recovery controls and last copy of the text stay outside the web content process.
    struct CanvasCodeView: View {
        @Environment(\.theme) private var theme
        private var dress = PageDress()
        @Environment(\.onScreen) private var onScreen
        @State private var page: CodePage?
        @State private var restarted = false
        @State private var plain = false
        @State private var restoreFailed = false

        let session: RuntimeSession
        let store: CanvasStore
        let code: CanvasCodeSession

        var body: some View {
            ZStack {
                if let page {
                    if page.failed {
                        if restarted {
                            recovery(page)
                                .onAppear { page.keys?.cancel() }
                        } else {
                            Spinner(size: 20)
                                .task(id: onScreen) {
                                    guard onScreen else { return }
                                    try? await Task.sleep(for: .seconds(1))
                                    guard !Task.isCancelled else { return }
                                    restarted = true
                                    open()
                                }
                        }
                    } else {
                        WebView(page.page)
                            .webViewLinkPreviews(.disabled)
                            .webViewBackForwardNavigationGestures(.disabled)
                            .webViewMagnificationGestures(.disabled)
                            .id(ObjectIdentifier(page))
                            .overlay { if !page.ready { Spinner(size: 20) } }
                            .task(id: onScreen) {
                                if onScreen { await page.monitor() }
                            }
                    }
                } else if restoreFailed {
                    Button { restoreFailed = false } label: { Text("Reopen Code", bundle: .module) }
                        .buttonStyle(.kodosi(.secondary, size: .small))
                } else {
                    Spinner(size: 20)
                        .task {
                            do {
                                try await store.restoreCode(code)
                                if !Task.isCancelled { open() }
                            } catch {
                                if !Task.isCancelled { restoreFailed = true }
                            }
                        }
                        .task {
                            try? await Task.sleep(for: .seconds(10), clock: .suspending)
                            if !Task.isCancelled, page == nil { restoreFailed = true }
                        }
                }
            }
            .background {
                PageKeyReturn(scheme: HostedPage.Kind.code.scheme, ready: page?.ready == true && page?.failed == false) { page?.keys = $0 }
            }
            .onChange(of: onScreen) { _, visible in
                if !visible { page?.keys?.cancel() }
            }
            .onDisappear {
                page?.keys?.cancel()
                store.flushCodeDrafts()
                page?.close()
                page = nil
            }
            .onChange(of: dress.look) { _, look in page?.restyle(look) }
            .onChange(of: dress.scale) { _, scale in page?.rescale(scale) }
            .onChange(of: session.canvas?.code) { _, target in
                page?.keys?.cancel()
                store.saw(.code, in: session.id)
                page?.show(target)
            }
            .onChange(of: code.requests) { _, _ in page?.show(session.canvas?.code, requested: true) }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("canvas.code.view")
        }

        private func open() {
            let preview = page?.preview
            page?.close()
            plain = false
            page = CodePage(link: store.codeLink(session.id), store: store, code: code, target: session.canvas?.code,
                            look: dress.look, scale: dress.scale, preview: preview)
        }

        @ContentBuilder
        private func recovery(_ page: CodePage) -> some View {
            let source = code.draft?["text"] ?? page.preview
            if plain, let source {
                VStack(spacing: 0) {
                    HStack {
                        Text("Plain text", bundle: .module).appTextStyle(.subhead)
                        Spacer()
                        reopen
                    }
                    .padding(10)
                    Hairline()
                    ScrollView([.horizontal, .vertical]) {
                        Text(verbatim: source).appTextStyle(.mono).textSelection(.enabled).fixedSize().padding(12)
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                }
                .foregroundStyle(theme.colors.ink)
            } else {
                let note = code.draft == nil ? nil : String(localized: "Recent typing may be missing.", bundle: .module)
                SessionStateCard(symbol: .code, title: String(localized: "Code stopped responding", bundle: .module), message: note) {
                    FlowLayout(spacing: 8) {
                        if source != nil {
                            Button { plain = true } label: { Text("Plain text", bundle: .module) }
                                .buttonStyle(.kodosi(.secondary, size: .small))
                                .accessibilityIdentifier("canvas.code.plain")
                        }
                        reopen
                    }
                }
            }
        }

        private var reopen: some View {
            Button {
                restarted = false
                open()
            } label: { Text("Reopen Code", bundle: .module) }
                .buttonStyle(.kodosi(.secondary, size: .small))
                .accessibilityIdentifier("canvas.code.reopen")
        }
    }

    @Observable
    @MainActor
    private final class CodePage: HostedPage {
        private static let mostBytes = 8 * 1024 * 1024
        private let link: PipeLink
        private let code: CanvasCodeSession
        private let store: CanvasStore
        @ObservationIgnored weak var keys: PageKeyReturn.Holder?
        @ObservationIgnored private var target: CanvasCodeTarget?
        @ObservationIgnored private var initialTarget: CanvasCodeTarget?
        @ObservationIgnored private var closed = false
        @ObservationIgnored private var outstanding = 0
        @ObservationIgnored private var frames = 0
        @ObservationIgnored private var missed = 0
        @ObservationIgnored private(set) var preview: String?
        private(set) var failed = false

        init(link: PipeLink, store: CanvasStore, code: CanvasCodeSession, target: CanvasCodeTarget?, look: [String: String], scale: Double, preview: String?) {
            self.link = link
            self.code = code
            self.store = store
            self.target = target
            self.preview = preview
            super.init(.code, look: look, scale: scale)
            link.onFrame = { [weak self] frame in
                MainActor.assumeIsolated { self?.deliver(frame) }
            }
            link.onNews = { [weak self] news in
                MainActor.assumeIsolated {
                    switch news {
                    case .open: self?.call("attach()")
                    case .lost: self?.call("detach()")
                    case .closed: self?.fail()
                    }
                }
            }
        }

        override var options: (script: String, values: [String: any Sendable]) {
            initialTarget = target
            return ("""
            target: JSON.parse(targetJSON), lastDraft: lastDraft ?? undefined,
            lastRoute: JSON.parse(routeJSON) ?? undefined,
            recover: root => ask("recover", {root}),
            claim: (root, id, discard) => ask("claim", {root, id, discard}),
            visited: ({root, kind, path, staged, commit, top}) => tell("visited", JSON.stringify({root, kind, path, staged, commit, top})),
            draft: value => tell("draft", value), preview: value => tell("preview", value),
            pending: value => tell("pending", !!value), copy: text => tell("copy", text)
            """, ["targetJSON": targetJSON(code.opening(target)), "lastDraft": code.draft ?? NSNull(), "routeJSON": code.routeJSON ?? "null"])
        }

        private func targetJSON(_ target: CanvasCodeTarget?) -> String {
            guard let target, let data = try? JSONEncoder().encode(target) else { return "null" }
            return String(decoding: data, as: UTF8.self)
        }

        func show(_ target: CanvasCodeTarget?, requested: Bool = false) {
            self.target = target
            guard target != nil, isHosted, !closed else { return }
            call("show(JSON.parse(target), requested)", ["target": targetJSON(target), "requested": requested])
        }

        override func opened() {
            if initialTarget != target { show(target) }
            Task { [weak self] in
                guard let self, !closed else { return }
                do { try await link.open() }
                catch { fail() }
            }
        }

        override func stopped() {
            fail()
        }

        override func close() {
            guard !closed else { return }
            closed = true
            link.close()
            super.close()
        }

        private func fail() {
            guard !closed else { return }
            if !code.pending { keys?.hold(scheme) }
            failed = true
            close()
        }

        /// The editor may be stalled. Never let the page's message queue grow without a bound.
        private func deliver(_ frame: Data) {
            guard !closed else { return }
            guard frames < 64, frame.count <= Self.mostBytes, outstanding + frame.count <= 2 * Self.mostBytes else { return fail() }
            frames += 1
            outstanding += frame.count
            call("deliver(data); webkit.messageHandlers.tell.postMessage({type:'delivered', data:size})",
                 ["data": frame.base64EncodedString(), "size": frame.count])
        }

        override func answer(_ question: String, _ data: Any?) async throws -> Any? {
            guard !closed, question == "recover" || question == "claim",
                  let parts = data as? [String: Any], let root = parts["root"] as? String else { return nil }
            let id = question == "claim" ? parts["id"] as? String : nil
            let discard = id != nil && parts["discard"] as? Bool == true
            return try await store.recoverCode(code, root: root, claim: id, discard: discard)
        }

        override func hear(_ type: String, _ data: Any?) {
            guard !closed else { return }
            switch type {
            case "frame":
                guard let bytes = data as? String, bytes.utf8.count <= 4 * ((Self.mostBytes + 2) / 3),
                      let frame = Data(base64Encoded: bytes), frame.count <= Self.mostBytes,
                      link.send(frame) else { return fail() }
            case "draft":
                if data is NSNull {
                    store.keepCode(nil, in: code)
                } else if let value = data as? [String: String], let text = value["text"], text.utf8.count <= Self.mostBytes {
                    store.keepCode(value, in: code)
                }
            case "visited":
                if let route = data as? String, route.utf8.count <= 64 * 1024 { code.routeJSON = route }
            case "preview":
                if let source = data as? String, source.utf8.count <= Self.mostBytes { preview = source }
            case "copy":
                if let text = data as? String, text.utf8.count <= Self.mostBytes { Pasteboard.copy(text) }
            case "pending": code.pointed(target, waiting: data as? Bool == true)
            case "delivered":
                guard frames > 0, let size = data as? Int, (0 ... outstanding).contains(size) else { return fail() }
                outstanding -= size
                frames -= 1
            case "alive": missed = 0
            default: break
            }
        }

        /// JavaScript timeouts stop with its event loop. Keep this deadline in the app, paused while hidden or asleep.
        func monitor() async {
            watch(true)
            defer { watch(false) }
            missed = 0
            while !closed {
                do { try await Task.sleep(for: .seconds(4), clock: .suspending) }
                catch { return }
                guard !closed, !Task.isCancelled else { return }
                guard missed < 3 else { return fail() }
                missed += 1
                if isHosted, ready {
                    call("ping() && webkit.messageHandlers.tell.postMessage({type:'alive'})")
                }
            }
        }
    }
#endif
