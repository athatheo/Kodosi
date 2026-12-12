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
    let reqId: String
    let targetId: String
    let payload: NotesSharePayload
}

private struct NotesPickedFile: Encodable {
    let name: String
    let mime: String
    let size: Int
    let data: String?
    let localPath: String?
}

private struct NotesImportedDoc: Encodable {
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
        case pickedFiles([NotesPickedFile])
        case pastedImage(NotesPickedFile?)
        case importedDocs([NotesImportedDoc])
        case sendResult(String, Bool)
        case shownFile(Bool)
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
        send: (targetId, payload) => new Promise((resolve) => {
          const reqId = crypto.randomUUID();
          window._notesSendResolvers = window._notesSendResolvers || new Map();
          window._notesSendResolvers.set(reqId, resolve);
          webkit.messageHandlers.send.postMessage(JSON.stringify({ reqId, targetId, payload }));
        }),
        share: (payload) => webkit.messageHandlers.share.postMessage(JSON.stringify(payload)),
        pickFile: hasHostPick ? () => new Promise((resolve) => {
          window._notesPickResolve = resolve;
          webkit.messageHandlers.pickFile.postMessage(true);
        }) : undefined,
        readClipboardImage: hasHostPick ? () => new Promise((resolve) => {
          window._notesPasteImageResolve = resolve;
          webkit.messageHandlers.readClipboardImage.postMessage(true);
        }) : undefined,
        importMarkdown: hasHostImport ? () => new Promise((resolve) => {
          window._notesImportResolve = resolve;
          webkit.messageHandlers.importMarkdown.postMessage(true);
        }) : undefined,
        saveFile: hasHostSave ? (file) => webkit.messageHandlers.saveFile.postMessage(JSON.stringify(file)) : undefined,
        showFile: hasHostShow ? (path) => new Promise((resolve) => {
          window._notesShowResolve = resolve;
          webkit.messageHandlers.showFile.postMessage(path);
        }) : undefined,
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
        page = WebPage(configuration: configuration, navigationDecider: NotesNavigation())
        let (stream, calls) = AsyncStream.makeStream(of: Call.self)
        self.calls = calls
        messages.frame = post
        messages.close = close
        messages.ready = { [weak self] in self?.ready = true }
        messages.onSend = { [weak self] reqId, targetId, payload in
            guard let self else { return }
            Task { @MainActor [weak self] in
                let ok = await onSend?(targetId, payload) ?? false
                self?.ask(.sendResult(reqId, ok))
            }
        }
        messages.onShare = onShare
        messages.onOpenUrl = onOpenUrl
        messages.onPickFile = { [weak self] in
            self?.presentFilePicker()
        }
        messages.onReadClipboardImage = { [weak self] in
            self?.readClipboardImage()
        }
        messages.onImportMarkdown = { [weak self] in
            self?.presentMarkdownImporter()
        }
        messages.onSaveFile = { [weak self] file in
            self?.presentFileSaver(file)
        }
        messages.onShowFile = { [weak self] path in
            self?.showFile(path)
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
        messages.onSend = { [weak self] reqId, targetId, payload in
            guard let self else { return }
            Task { @MainActor [weak self] in
                let ok = await onSend?(targetId, payload) ?? false
                self?.ask(.sendResult(reqId, ok))
            }
        }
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
        case let .pickedFiles(files):
            let json = encodeJSON(files)
            _ = try? await page.callJavaScript(
                "if (window._notesPickResolve) { const r = window._notesPickResolve; window._notesPickResolve = undefined; r(JSON.parse(filesJson)); }",
                arguments: ["filesJson": json],
                contentWorld: .page,
            )
        case let .pastedImage(file):
            let json = file.map { encodeJSON($0) } ?? "null"
            _ = try? await page.callJavaScript(
                "if (window._notesPasteImageResolve) { const r = window._notesPasteImageResolve; window._notesPasteImageResolve = undefined; r(JSON.parse(fileJson)); }",
                arguments: ["fileJson": json],
                contentWorld: .page,
            )
        case let .importedDocs(docs):
            let json = encodeJSON(docs)
            _ = try? await page.callJavaScript(
                "if (window._notesImportResolve) { const r = window._notesImportResolve; window._notesImportResolve = undefined; r(JSON.parse(docsJson)); }",
                arguments: ["docsJson": json],
                contentWorld: .page,
            )
        case let .sendResult(reqId, ok):
            _ = try? await page.callJavaScript(
                "if (window._notesSendResolvers?.has(reqId)) { const r = window._notesSendResolvers.get(reqId); window._notesSendResolvers.delete(reqId); r(ok); }",
                arguments: ["reqId": reqId, "ok": ok],
                contentWorld: .page,
            )
        case let .shownFile(here):
            _ = try? await page.callJavaScript(
                "if (window._notesShowResolve) { const r = window._notesShowResolve; window._notesShowResolve = undefined; r(here); }",
                arguments: ["here": here],
                contentWorld: .page,
            )
        }
    }

    private nonisolated static func readBounded(_ url: URL, maxBytes: Int) -> Data? {
        guard maxBytes > 0, let handle = try? FileHandle(forReadingFrom: url) else { return nil }
        defer { try? handle.close() }
        guard let data = try? handle.read(upToCount: maxBytes + 1), data.count <= maxBytes else { return nil }
        return data
    }

    private func presentMarkdownImporter() {
        #if os(macOS)
            let panel = NSOpenPanel()
            panel.allowsMultipleSelection = true
            panel.canChooseDirectories = false
            panel.canChooseFiles = true
            var types: [UTType] = [.plainText]
            if let md = UTType(filenameExtension: "md") {
                types.insert(md, at: 0)
            }
            if let markdown = UTType(filenameExtension: "markdown") {
                types.append(markdown)
            }
            panel.allowedContentTypes = types
            panel.begin { [weak self] response in
                guard let self else { return }
                guard response == .OK else {
                    ask(.importedDocs([]))
                    return
                }
                let urls = Array(panel.urls.prefix(20))
                Task.detached(priority: .userInitiated) {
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
                    await MainActor.run { [weak self] in
                        self?.ask(.importedDocs(docs))
                    }
                }
            }
        #else
            ask(.importedDocs([]))
        #endif
    }

    private func presentFilePicker() {
        #if os(macOS)
            let panel = NSOpenPanel()
            panel.allowsMultipleSelection = true
            panel.canChooseDirectories = false
            panel.canChooseFiles = true
            panel.begin { [weak self] response in
                guard let self else { return }
                guard response == .OK else {
                    ask(.pickedFiles([]))
                    return
                }
                let urls = Array(panel.urls.prefix(20))
                Task.detached(priority: .userInitiated) {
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
                    await MainActor.run { [weak self] in
                        self?.ask(.pickedFiles(picked))
                    }
                }
            }
        #else
            ask(.pickedFiles([]))
        #endif
    }

    private func readClipboardImage() {
        #if os(macOS)
            let pasteboard = NSPasteboard.general
            let maxBytes = 25 * 1024 * 1024
            if let urls = pasteboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] {
                for url in urls {
                    let type = (try? url.resourceValues(forKeys: [.contentTypeKey]).contentType) ?? UTType(filenameExtension: url.pathExtension)
                    let mime = type?.preferredMIMEType ?? ""
                    guard type?.conforms(to: .image) == true || mime.hasPrefix("image/") else { continue }
                    if let bytes = Self.readBounded(url, maxBytes: maxBytes) {
                        let resolvedMime = mime.isEmpty ? "image/png" : mime
                        ask(.pastedImage(NotesPickedFile(
                            name: url.lastPathComponent,
                            mime: resolvedMime,
                            size: bytes.count,
                            data: bytes.base64EncodedString(),
                            localPath: url.path(percentEncoded: false),
                        )))
                        return
                    }
                }
            }
            if let png = pasteboard.data(forType: .png), png.count <= maxBytes {
                ask(.pastedImage(NotesPickedFile(
                    name: "image.png",
                    mime: "image/png",
                    size: png.count,
                    data: png.base64EncodedString(),
                    localPath: nil,
                )))
                return
            }
            if let image = NSImage(pasteboard: pasteboard),
               let tiff = image.tiffRepresentation,
               let rep = NSBitmapImageRep(data: tiff),
               let png = rep.representation(using: .png, properties: [:]),
               png.count <= maxBytes
            {
                ask(.pastedImage(NotesPickedFile(
                    name: "image.png",
                    mime: "image/png",
                    size: png.count,
                    data: png.base64EncodedString(),
                    localPath: nil,
                )))
                return
            }
            ask(.pastedImage(nil))
        #else
            ask(.pastedImage(nil))
        #endif
    }

    private func showFile(_ path: String) {
        #if os(macOS)
            let here = FileManager.default.fileExists(atPath: path)
            if here {
                NSWorkspace.shared.activateFileViewerSelecting([URL(filePath: path)])
            }
            ask(.shownFile(here))
        #endif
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
private final class NotesMessages: NSObject, WKScriptMessageHandler {
    static let names = ["notes", "finished", "ready", "close", "copy", "send", "share", "pickFile", "readClipboardImage", "importMarkdown", "saveFile", "showFile", "openUrl"]

    var frame: (String) -> Void = { _ in }
    var finished: (() -> Void)?
    var ready: () -> Void = {}
    var close: () -> Void = {}
    var onSend: ((String, String, NotesSharePayload) -> Void)?
    var onShare: ((NotesSharePayload) -> Void)?
    var onPickFile: () -> Void = {}
    var onReadClipboardImage: () -> Void = {}
    var onImportMarkdown: () -> Void = {}
    var onSaveFile: (NotesFilePayload) -> Void = { _ in }
    var onShowFile: (String) -> Void = { _ in }
    var onOpenUrl: ((URL) -> Void)?

    func userContentController(_: WKUserContentController, didReceive message: WKScriptMessage) {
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
        case "send":
            if let text, let envelope = try? JSONDecoder().decode(NotesSendEnvelope.self, from: Data(text.utf8)) {
                onSend?(envelope.reqId, envelope.targetId, envelope.payload)
            }
        case "share":
            if let text, let payload = try? JSONDecoder().decode(NotesSharePayload.self, from: Data(text.utf8)) {
                onShare?(payload)
            }
        case "pickFile":
            onPickFile()
        case "readClipboardImage":
            onReadClipboardImage()
        case "importMarkdown":
            onImportMarkdown()
        case "saveFile":
            if let text, let payload = try? JSONDecoder().decode(NotesFilePayload.self, from: Data(text.utf8)) {
                onSaveFile(payload)
            }
        case "showFile":
            if let text {
                onShowFile(text)
            }
        case "openUrl":
            if let text, let url = URL(string: text), ["http", "https"].contains(url.scheme?.lowercased() ?? "") {
                onOpenUrl?(url)
            }
        default:
            break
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
