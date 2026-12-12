#if os(macOS)
    import AppKit
#else
    import UIKit
#endif
import KodosiBridge
import SwiftUI
import UniformTypeIdentifiers
import WebKit

public struct NotesTarget: Equatable, Encodable, Sendable {
    public let id: String
    public let name: String
    public let subtitle: String?
    public let kind: String
    public let state: String

    public init(id: String, name: String, subtitle: String? = nil, kind: String = "session", state: String = "idle") {
        self.id = id
        self.name = name
        self.subtitle = subtitle
        self.kind = kind
        self.state = state
    }
}

public struct NotesSharePayload: Equatable, Decodable, Sendable {
    public let title: String
    public let text: String
    public let plainText: String
    public let immediate: Bool?
}

public struct NotesFilePayload: Equatable, Decodable, Sendable {
    public let name: String
    public let mime: String
    public let data: String
}

private struct NotesSendEnvelope: Decodable {
    let targetId: String
    let payload: NotesSharePayload
}

private struct NotesPickedFile: Encodable, Sendable {
    let name: String
    let mime: String
    let size: Int
    let data: String?
    let localPath: String?
}

private struct NotesImportedDoc: Encodable, Sendable {
    let name: String
    let text: String
}

@MainActor
@Observable
final class NotesPage {
    nonisolated static let scheme = "kodosi-notes"

    private enum Call {
        case deliver(String)
        case show
        case hide
        case finish
        case reopen
        case restyle([String: String])
        case rescale(Double)
        case targets([NotesTarget])
    }

    // A page in a window of its own stays until the person closes the window.
    #if os(macOS)
        private static let lowers = false
        private static let hasHostPick = true
        private static let hasHostImport = true
        private static let hasHostSave = true
        private static let hasHostShow = true
    #else
        private static let lowers = true
        private static let hasHostPick = false
        private static let hasHostImport = false
        private static let hasHostSave = true
        private static let hasHostShow = false
    #endif

    private static let boot = """
    window.notesHost = window.notesView.hosted(
      {
        theme, language, scale,
        targets: JSON.parse(targetsJson),
        ready: () => webkit.messageHandlers.ready.postMessage(true),
        close: lowers ? () => webkit.messageHandlers.close.postMessage(true) : undefined,
        copy: (text) => webkit.messageHandlers.copy.postMessage(text),
        send: (targetId, payload) => webkit.messageHandlers.send.postMessage(JSON.stringify({ targetId, payload })),
        share: (payload) => webkit.messageHandlers.share.postMessage(JSON.stringify(payload)),
        pickFile: hasHostPick ? () => webkit.messageHandlers.pickFile.postMessage(true).then(JSON.parse) : undefined,
        readClipboardImage: hasHostPick ? () => webkit.messageHandlers.readClipboardImage.postMessage(true).then(JSON.parse) : undefined,
        importMarkdown: hasHostImport ? () => webkit.messageHandlers.importMarkdown.postMessage(true).then(JSON.parse) : undefined,
        saveFile: hasHostSave ? (file) => webkit.messageHandlers.saveFile.postMessage(JSON.stringify(file)) : undefined,
        showFile: hasHostShow ? (path) => webkit.messageHandlers.showFile.postMessage(path) : undefined,
        openUrl: (url) => webkit.messageHandlers.openUrl.postMessage(url),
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
    @ObservationIgnored private var currentTargets: [NotesTarget]
    @ObservationIgnored private var calls: AsyncStream<Call>.Continuation?
    @ObservationIgnored private var tasks: [Task<Void, Never>] = []
    @ObservationIgnored private var booted = false
    private(set) var ready = false

    init(
        look: [String: String],
        scale: Double,
        targets: [NotesTarget],
        post: @escaping (String) -> Void,
        close: @escaping () -> Void,
        onSend: ((String, NotesSharePayload) async -> Bool)?,
        onShare: ((NotesSharePayload) -> Void)?,
        onOpenUrl: ((URL) -> Void)?,
    ) {
        self.look = look
        self.scale = scale
        currentTargets = targets
        var configuration = WebPage.Configuration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.urlSchemeHandlers[URLScheme(Self.scheme)!] = ViewBundleHandler(folder: "NotesViews")
        configuration.upgradeKnownHostsToHTTPS = false
        scripts = configuration.userContentController
        for name in NotesMessages.names {
            scripts.add(messages, contentWorld: .page, name: name)
        }
        for name in NotesMessages.requests {
            scripts.addScriptMessageHandler(messages, contentWorld: .page, name: name)
        }
        page = WebPage(configuration: configuration, navigationDecider: NotesNavigation())
        let (stream, calls) = AsyncStream.makeStream(of: Call.self)
        self.calls = calls
        messages.frame = post
        messages.close = close
        messages.ready = { [weak self] in self?.ready = true }
        updateHandlers(onSend: onSend, onShare: onShare, onOpenUrl: onOpenUrl)
        messages.onSaveFile = { [weak self] file in
            self?.presentFileSaver(file)
        }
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

    func updateHandlers(
        onSend: ((String, NotesSharePayload) async -> Bool)?,
        onShare: ((NotesSharePayload) -> Void)?,
        onOpenUrl: ((URL) -> Void)?,
    ) {
        messages.onSend = onSend
        messages.onShare = onShare
        messages.onOpenUrl = onOpenUrl
    }

    func deliver(_ frame: String) {
        ask(.deliver(frame))
    }

    /// Visibility drives both WebKit recovery and the notebook subscription.
    /// Hiding the sheet flushes pending drafts even if the scene disappears first.
    func watch(_ watched: Bool) {
        guard messages.finished == nil, calls != nil, pause.watched != watched else { return }
        pause.watch(watched)
        ask(watched ? .show : .hide)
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

    func setTargets(_ targets: [NotesTarget]) {
        guard targets != currentTargets else { return }
        currentTargets = targets
        ask(.targets(targets))
    }

    func finish(_ done: @escaping () -> Void) {
        guard booted, calls != nil else {
            done()
            return
        }
        watch(false)
        messages.finished = done
        ask(.finish)
        tasks.append(Task { [weak self] in
            guard await (try? Task.sleep(for: .seconds(2))) != nil else { return }
            self?.messages.finished?()
        })
    }

    func close() {
        messages.stopped = true
        messages.finished = nil
        scripts.removeAllScriptMessageHandlers()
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

    private func encodeJSON(_ value: some Encodable) -> String {
        guard let data = try? JSONEncoder().encode(value) else { return "[]" }
        return String(decoding: data, as: UTF8.self)
    }

    private func make(_ call: Call) async {
        switch call {
        case let .deliver(frame):
            _ = try? await page.callJavaScript("notesHost.deliver(frame)", arguments: ["frame": frame], contentWorld: .page)
        case .show:
            _ = try? await page.callJavaScript("notesHost.show()", contentWorld: .page)
        case .hide:
            _ = try? await page.callJavaScript("notesHost.hide()", contentWorld: .page)
        case .finish:
            // Keep processing incoming frames while the editor waits for the last receipt.
            _ = try? await page.callJavaScript(
                "notesHost.afterSaves(() => webkit.messageHandlers.finished.postMessage(true))",
                contentWorld: .page,
            )
        case .reopen:
            _ = try? await page.callJavaScript("notesHost.reopen()", contentWorld: .page)
        case let .restyle(look):
            _ = try? await page.callJavaScript("notesHost.restyle(look)", arguments: ["look": look], contentWorld: .page)
        case let .rescale(scale):
            _ = try? await page.callJavaScript("notesHost.rescale(scale)", arguments: ["scale": scale], contentWorld: .page)
        case let .targets(targets):
            let json = encodeJSON(targets)
            _ = try? await page.callJavaScript(
                "notesHost.setTargets(JSON.parse(targetsJson))",
                arguments: ["targetsJson": json],
                contentWorld: .page,
            )
        }
    }

    private func presentFileSaver(_ file: NotesFilePayload) {
        guard let bytes = Data(base64Encoded: file.data) else { return }
        #if os(macOS)
            let panel = NSSavePanel()
            panel.nameFieldStringValue = file.name
            panel.begin { response in
                guard response == .OK, let url = panel.url else { return }
                try? bytes.write(to: url, options: .atomic)
            }
        #else
            let safeName = URL(fileURLWithPath: file.name).lastPathComponent
            let target = FileManager.default.temporaryDirectory.appendingPathComponent(safeName.isEmpty ? "note.md" : safeName)
            guard (try? bytes.write(to: target, options: .atomic)) != nil,
                  let scene = UIApplication.shared.connectedScenes.first(where: { $0.activationState == .foregroundActive }) as? UIWindowScene,
                  let root = scene.windows.first(where: \.isKeyWindow)?.rootViewController
            else { return }
            var presenter = root
            while let presented = presenter.presentedViewController {
                presenter = presented
            }
            let controller = UIActivityViewController(activityItems: [target], applicationActivities: nil)
            if let popover = controller.popoverPresentationController {
                popover.sourceView = presenter.view
                popover.sourceRect = CGRect(x: presenter.view.bounds.midX, y: 80, width: 1, height: 1)
                popover.permittedArrowDirections = .up
            }
            presenter.present(controller, animated: true)
        #endif
    }

    private func stayOpen() async {
        let start = URL(string: "\(Self.scheme)://view/index.html")!
        var failures = 0
        while !Task.isCancelled {
            do {
                for try await _ in page.load(URLRequest(url: start)) {}
                _ = try await page.callJavaScript(
                    Self.boot,
                    arguments: [
                        "theme": look,
                        "language": AppLanguage.current,
                        "scale": scale,
                        "lowers": Self.lowers,
                        "hasHostPick": Self.hasHostPick,
                        "hasHostImport": Self.hasHostImport,
                        "hasHostSave": Self.hasHostSave,
                        "hasHostShow": Self.hasHostShow,
                        "targetsJson": encodeJSON(currentTargets),
                    ],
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
private final class NotesMessages: NSObject, WKScriptMessageHandler, WKScriptMessageHandlerWithReply {
    static let names = ["notes", "finished", "ready", "close", "copy", "share", "saveFile", "openUrl"]
    static let requests = ["send", "pickFile", "readClipboardImage", "importMarkdown", "showFile"]

    var frame: (String) -> Void = { _ in }
    var stopped = false
    var finished: (() -> Void)?
    var ready: () -> Void = {}
    var close: () -> Void = {}
    var onSend: ((String, NotesSharePayload) async -> Bool)?
    var onShare: ((NotesSharePayload) -> Void)?
    var onSaveFile: (NotesFilePayload) -> Void = { _ in }
    var onOpenUrl: ((URL) -> Void)?

    func userContentController(_: WKUserContentController, didReceive message: WKScriptMessage) {
        guard !stopped, message.frameInfo.isMainFrame else { return }
        let text = message.body as? String
        switch message.name {
        case "finished":
            finished?()
        case "notes":
            if let text {
                frame(text)
            }
        case _ where finished != nil:
            break
        case "ready":
            ready()
        case "close":
            close()
        case "copy":
            if let text {
                copy(text)
            }
        case "share":
            if let text, let payload = try? JSONDecoder().decode(NotesSharePayload.self, from: Data(text.utf8)) {
                onShare?(payload)
            }
        case "saveFile":
            if let text, let payload = try? JSONDecoder().decode(NotesFilePayload.self, from: Data(text.utf8)) {
                onSaveFile(payload)
            }
        case "openUrl":
            if let text, let url = URL(string: text), ["http", "https"].contains(url.scheme?.lowercased() ?? "") {
                onOpenUrl?(url)
            }
        default:
            break
        }
    }

    /// WebKit routes each reply to the document and Promise that requested it.
    func userContentController(
        _: WKUserContentController,
        didReceive message: WKScriptMessage,
        replyHandler: @escaping @MainActor @Sendable (Any?, String?) -> Void,
    ) {
        Task { @MainActor in
            let result = try? await reply(to: message)
            replyHandler(result ?? NSNull(), nil)
        }
    }

    private func reply(to message: WKScriptMessage) async throws -> Any? {
        guard !stopped, finished == nil, message.frameInfo.isMainFrame else { return nil }
        switch message.name {
        case "send":
            guard let text = message.body as? String,
                  let envelope = try? JSONDecoder().decode(NotesSendEnvelope.self, from: Data(text.utf8))
            else { return false }
            return await onSend?(envelope.targetId, envelope.payload) ?? false
        #if os(macOS)
            case "pickFile", "importMarkdown":
                let markdown = message.name == "importMarkdown"
                let panel = NSOpenPanel()
                panel.allowsMultipleSelection = true
                panel.canChooseDirectories = false
                if markdown {
                    panel.allowedContentTypes = ["md", "markdown"].compactMap { UTType(filenameExtension: $0) } + [.plainText]
                }
                guard await panel.begin() == .OK, !stopped else { return "[]" }
                return try await Self.selection(Array(panel.urls.prefix(20)), markdown: markdown)
            case "readClipboardImage":
                let board = NSPasteboard.general
                let urls = board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
                let change = board.changeCount
                if let file = try await Self.clipboardFile(Array(urls.prefix(20))) {
                    return file
                }
                guard !stopped, change == board.changeCount else { return "null" }
                if let png = board.data(forType: .png) {
                    return try await Self.clipboardPNG(png)
                }
                guard let image = NSImage(pasteboard: board),
                      let tiff = image.tiffRepresentation
                else { return "null" }
                return try await Self.clipboardPNG(tiff, convert: true)
            case "showFile":
                guard let path = message.body as? String, FileManager.default.fileExists(atPath: path) else { return false }
                NSWorkspace.shared.activateFileViewerSelecting([URL(filePath: path)])
                return true
        #endif
        default:
            return nil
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

#if os(macOS)
    private extension NotesMessages {
        nonisolated static func readBounded(_ url: URL, maxBytes: Int) -> Data? {
            guard maxBytes > 0, let handle = try? FileHandle(forReadingFrom: url) else { return nil }
            defer { try? handle.close() }
            guard let data = try? handle.read(upToCount: maxBytes + 1), data.count <= maxBytes else { return nil }
            return data
        }

        @concurrent
        static func selection(_ urls: [URL], markdown: Bool) async throws -> String {
            if markdown {
                var budget = 2 * 1024 * 1024
                var docs: [NotesImportedDoc] = []
                for url in urls {
                    let maxRead = min(budget, 256 * 1024)
                    guard maxRead > 0 else { break }
                    if let reported = try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize, reported > maxRead {
                        continue
                    }
                    guard let data = Self.readBounded(url, maxBytes: maxRead),
                          let text = String(data: data, encoding: .utf8)
                    else { continue }
                    budget -= data.count
                    docs.append(NotesImportedDoc(name: url.lastPathComponent, text: text))
                }
                return try encoded(docs)
            }
            var budget = 30 * 1024 * 1024
            var picked: [NotesPickedFile] = []
            for url in urls {
                let values = try? url.resourceValues(forKeys: [.fileSizeKey, .contentTypeKey])
                let reportedSize = values?.fileSize ?? -1
                let type = values?.contentType ?? UTType(filenameExtension: url.pathExtension)
                let mime = type?.preferredMIMEType ?? "application/octet-stream"
                let isImage = type?.conforms(to: .image) == true || mime.hasPrefix("image/")
                let maxRead = min(budget, isImage ? 25 * 1024 * 1024 : 22 * 1024)
                var encoded: String?
                var actualSize = max(0, reportedSize)
                if maxRead > 0, reportedSize <= maxRead, let bytes = Self.readBounded(url, maxBytes: maxRead) {
                    budget -= bytes.count
                    actualSize = bytes.count
                    encoded = bytes.base64EncodedString()
                }
                picked.append(NotesPickedFile(
                    name: url.lastPathComponent,
                    mime: mime,
                    size: actualSize,
                    data: encoded,
                    localPath: url.path(percentEncoded: false),
                ))
            }
            return try encoded(picked)
        }

        @concurrent
        static func clipboardFile(_ urls: [URL]) async throws -> String? {
            for url in urls {
                let type = (try? url.resourceValues(forKeys: [.contentTypeKey]).contentType) ?? UTType(filenameExtension: url.pathExtension)
                guard let type, type.conforms(to: .image),
                      let data = readBounded(url, maxBytes: 25 * 1024 * 1024)
                else { continue }
                return try encoded(NotesPickedFile(
                    name: url.lastPathComponent, mime: type.preferredMIMEType ?? "image/png",
                    size: data.count, data: data.base64EncodedString(), localPath: url.path(percentEncoded: false),
                ))
            }
            return nil
        }

        @concurrent
        static func clipboardPNG(_ data: Data, convert: Bool = false) async throws -> String {
            let maxBytes = 25 * 1024 * 1024
            let png: Data
            if convert {
                guard let image = NSBitmapImageRep(data: data),
                      let converted = image.representation(using: .png, properties: [:])
                else { return "null" }
                png = converted
            } else {
                png = data
            }
            guard png.count <= maxBytes else { return "null" }
            return try encoded(NotesPickedFile(
                name: "image.png", mime: "image/png", size: png.count, data: png.base64EncodedString(), localPath: nil,
            ))
        }

        nonisolated static func encoded(_ value: some Encodable) throws -> String {
            try String(decoding: JSONEncoder().encode(value), as: UTF8.self)
        }
    }
#endif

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
