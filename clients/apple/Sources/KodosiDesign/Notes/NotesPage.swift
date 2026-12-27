#if os(macOS)
    import AppKit
#endif
import KodosiBridge
import SwiftUI
import WebKit

/// The page of the notebook.
@MainActor
@Observable
final class NotesPage: HostedPage {
    #if os(macOS)
        private static let isDesktop = true
    #else
        private static let isDesktop = false
    #endif

    @ObservationIgnored var actions: NotesActions
    @ObservationIgnored private let post: (String) -> Void
    @ObservationIgnored private let lower: () -> Void
    /// Only what was written still counts, until the notebook has it.
    @ObservationIgnored private var isFinishing = false

    init(look: [String: String], scale: Double, post: @escaping (String) -> Void, lower: @escaping () -> Void, actions: NotesActions) {
        self.post = post
        self.lower = lower
        self.actions = actions
        super.init(.notes, look: look, scale: scale)
    }

    override var options: (script: String, values: [String: any Sendable]) {
        let script = """
        dates,
        close: desktop ? undefined : () => tell("close"),
        copy: (text) => tell("copy", text),
        openChat: (session) => ask("openChat", session),
        reportSketch: () => tell("reportSketch"),
        newSession: canStart ? () => tell("newSession") : undefined,
        share: ({ text }) => tell("share", text),
        openUrl: (url) => tell("openUrl", url),
        saveFile: (file) => tell("saveFile", file),
        pickFile: desktop ? (most) => ask("pickFile", most).then(JSON.parse) : undefined,
        importMarkdown: desktop ? (most) => ask("importMarkdown", most).then(JSON.parse) : undefined,
        readClipboardImage: desktop ? () => ask("readClipboardImage").then(JSON.parse) : undefined,
        showFile: desktop ? (path) => ask("showFile", path) : undefined
        """
        let values: [String: any Sendable] = [
            "dates": AppLanguage.dates, "desktop": Self.isDesktop, "canStart": actions.newSession != nil,
        ]
        return (script, values)
    }

    override func hear(_ type: String, _ data: Any?) {
        switch (type, data as? String) {
        case let ("frame", frame?):
            post(frame)
        case _ where isFinishing:
            break
        case ("close", _):
            lower()
        case ("reportSketch", _):
            if isWatched { actions.reportSketch() }
        case ("newSession", _):
            actions.newSession?()
        case let ("copy", text?):
            Pasteboard.copy(text)
        case let ("share", text?):
            actions.share(text)
        case let ("openUrl", address?):
            if let url = URL(string: address), ["http", "https"].contains(url.scheme?.lowercased()) { actions.openUrl(url) }
        case ("saveFile", _):
            if let file = data as? [String: String], let name = file["name"], let bytes = Data(base64Encoded: file["data"] ?? "") {
                save(bytes, as: name)
            }
        default:
            break
        }
    }

    override func answer(_ question: String, _ data: Any?) async throws -> Any? {
        guard !isFinishing else { return nil }
        switch question {
        case "openChat":
            return actions.openChat(data as? String)
        #if os(macOS)
            case "pickFile", "importMarkdown":
                return try await NotesFiles.pick(markdown: question == "importMarkdown", most: data as? Int ?? 0)
            case "readClipboardImage":
                return try await NotesFiles.pasted()
            case "showFile":
                guard let path = data as? String, FileManager.default.fileExists(atPath: path) else { return false }
                NSWorkspace.shared.activateFileViewerSelecting([URL(filePath: path)])
                return true
        #endif
        default:
            return nil
        }
    }

    override func opened() {
        if isWatched { call("show()") }
    }

    override func watch(_ watched: Bool) {
        guard !isFinishing, isWatched != watched else { return }
        super.watch(watched)
        call(watched ? "show()" : "hide()")
    }

    func deliver(_ frame: String) {
        call("deliver(frame)", ["frame": frame])
    }

    func reopen() {
        if isWatched { call("reopen()") }
    }

    /// The notebook has all that was written once this is over.
    func save() async {
        await wait(for: "notesHost.save()")
    }

    /// Nobody writes here any more. The notebook has all of it once this is over.
    func finish() async {
        super.watch(false)
        isFinishing = true
        await wait(for: "(notesHost.hide(), notesHost.save())")
    }

    private func save(_ bytes: Data, as name: String) {
        #if os(macOS)
            let panel = NSSavePanel()
            panel.nameFieldStringValue = name
            panel.begin { response in
                guard response == .OK, let url = panel.url else { return }
                do { try bytes.write(to: url, options: .atomic) }
                catch { NSAlert(error: error).runModal() }
            }
        #else
            let safeName = URL(fileURLWithPath: name).lastPathComponent
            if let target = try? FileCopy.stage(named: safeName.isEmpty ? "note.md" : safeName, write: { try $0.write(contentsOf: bytes) }) {
                NotesView.share(target)
            }
        #endif
    }
}
