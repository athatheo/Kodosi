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

    public enum CanvasCodePages {
        /// Quit joins any saves already in progress.
        @MainActor
        public static func save() async {
            let saves = CodePage.open.allObjects.compactMap { $0.flush() }
            for save in saves { await save.value }
        }
    }

    /// The canvas header and recovery controls stay outside the web content process.
    struct CanvasCodeView: View {
        private var dress = PageDress()
        @Environment(\.onScreen) private var onScreen
        @State private var page: CodePage?
        @State private var restarted = false

        let session: RuntimeSession
        let store: CanvasStore
        let code: CanvasCodeSession

        var body: some View {
            ZStack {
                if let page {
                    if page.failed {
                        if restarted {
                            recovery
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
                } else {
                    Spinner(size: 20).onAppear { open() }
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
                page?.finish()
                page = nil
            }
            .onChange(of: dress.look) { _, look in page?.restyle(look) }
            .onChange(of: dress.scale) { _, scale in page?.rescale(scale) }
            .onChange(of: store.codeServers) { _, on in page?.serve(on) }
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
            page?.close()
            page = CodePage(link: store.codeLink(session.id), code: code, target: session.canvas?.code,
                            look: dress.look, scale: dress.scale, servers: store.codeServers)
        }

        private var recovery: some View {
            SessionStateCard(symbol: .code, title: String(localized: "Code stopped responding", bundle: .module),
                             message: String(localized: "Recent typing may be missing.", bundle: .module))
            {
                Button {
                    restarted = false
                    open()
                } label: { Text("Reopen Code", bundle: .module) }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("canvas.code.reopen")
            }
        }
    }

    @Observable
    @MainActor
    private final class CodePage: HostedPage {
        private static let mostBytes = 8 * 1024 * 1024
        static let open = NSHashTable<CodePage>.weakObjects()
        private let link: PipeLink
        private let code: CanvasCodeSession
        @ObservationIgnored weak var keys: PageKeyReturn.Holder?
        @ObservationIgnored private var target: CanvasCodeTarget?
        @ObservationIgnored private var launch: (target: CanvasCodeTarget?, servers: Bool)?
        @ObservationIgnored private var closed = false
        @ObservationIgnored private var leaving = false
        @ObservationIgnored private var saving: Task<Void, Never>?
        @ObservationIgnored private var outstanding = 0
        @ObservationIgnored private var frames = 0
        @ObservationIgnored private var missed = 0
        @ObservationIgnored private var servers: Bool
        private(set) var failed = false

        init(link: PipeLink, code: CanvasCodeSession, target: CanvasCodeTarget?, look: [String: String], scale: Double, servers: Bool) {
            self.link = link
            self.code = code
            self.target = target
            self.servers = servers
            super.init(.code, look: look, scale: scale)
            Self.open.add(self)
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
            launch = (target, servers)
            return ("""
            servers, target: JSON.parse(targetJSON),
            lastRoute: JSON.parse(routeJSON) ?? undefined,
            visited: route => tell("visited", JSON.stringify(route)),
            pending: value => tell("pending", !!value),
            handled: at => tell("handled", at),
            copy: text => tell("copy", text)
            """, ["servers": servers, "targetJSON": targetJSON(code.opening(target)), "routeJSON": code.routeJSON ?? "null"])
        }

        /// Whether a jump asks the language's server from now on.
        func serve(_ on: Bool) {
            guard on != servers else { return }
            servers = on
            call("serve(on)", ["on": on])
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
            if launch?.target != target { show(target) }
            if launch?.servers != servers { call("serve(on)", ["on": servers]) }
            launch = nil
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
            saving?.cancel()
            Self.open.remove(self)
            link.close()
            super.close()
        }

        func finish() {
            leaving = true
            if flush() == nil { close() }
        }

        /// Keep the call queue free to deliver the save response. The app owns the
        /// deadline because a stalled web process cannot run a JavaScript timer.
        func flush() -> Task<Void, Never>? {
            guard !closed, isHosted else { return nil }
            if let saving { return saving }
            saving = Task {
                try? await Task.sleep(for: .seconds(2))
                saving = nil
                if leaving { close() }
            }
            call("leave().finally(() => webkit.messageHandlers.tell.postMessage({type:'left'}))")
            return saving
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

        override func hear(_ type: String, _ data: Any?) {
            guard !closed else { return }
            switch type {
            case "frame":
                guard let bytes = data as? String, bytes.utf8.count <= 4 * ((Self.mostBytes + 2) / 3),
                      let frame = Data(base64Encoded: bytes), frame.count <= Self.mostBytes,
                      link.send(frame) else { return fail() }
            case "visited" where !leaving:
                if let route = data as? String, route.utf8.count <= 64 * 1024 { code.routeJSON = route }
            case "copy":
                if let text = data as? String, text.utf8.count <= Self.mostBytes { Pasteboard.copy(text) }
            case "pending" where !leaving: code.pending = data as? Bool == true
            case "handled" where !leaving:
                if let stamp = data as? UInt64 { code.handled(stamp) }
            case "left": saving?.cancel()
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
