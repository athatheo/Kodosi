import Foundation
import KodosiKit

public struct CanvasScreen: Decodable, Equatable, Sendable {
    public let shared: Bool
}

public struct Canvas: Decodable, Equatable, Sendable {
    @OrEmpty public private(set) var items: [CanvasItem]
    public let browser: CanvasBrowser?
    public let screen: CanvasScreen?
    #if os(macOS)
        public let code: CanvasCodeTarget?
    #endif
    public let open: CanvasOpen?
    public let change: CanvasOpen?
    @OrEmpty private(set) var marks: [CanvasMarks]
    let restored: UInt64?
    @OrEmpty public private(set) var home: String

    public var shown: [CanvasShown] {
        items.map(CanvasShown.item) + (browser.map { [CanvasShown.browser($0)] } ?? []) + (screen == nil ? [] : [.screen])
    }

    public var files: [CanvasItem] {
        items.reversed()
    }

    public var sections: [CanvasSection] {
        (items.isEmpty ? [] : [.files]) + (browser == nil ? [] : [.browser]) + (screen == nil ? [] : [.screen])
    }

    public func shown(_ key: String) -> CanvasShown? {
        shown.first { $0.key == key }
    }

    /// What people drew on this thing.
    public func marks(on key: String) -> CanvasMarks? {
        marks.first { $0.key == key }
    }

    /// What the runtime's canvas view reads of a canvas.
    var held: JSONValue {
        func mark(_ mark: CanvasOpen) -> JSONValue {
            ["key": .string(mark.key), "at": .uint(mark.at)]
        }
        return ["files": .array(items.map { ["key": .string($0.key), "changed": .uint($0.changed)] }), "screen": .bool(screen != nil),
                "browser": browser.map { JSONValue.uint($0.changed) }, "open": open.map(mark), "change": change.map(mark),
                "marks": .array(marks.map { ["key": .string($0.key), "at": .uint($0.at), "open": .bool($0.open)] }),
                "restored": restored.map(JSONValue.uint)]
    }

    public func opened(by link: String) -> CanvasShown? {
        let link = Array(link.utf8)
        let home = Array(home.utf8)
        let files = Array(items.map(\.key).joined(separator: "\n").utf8)
        let tabs = Array((browser?.tabs.map(\.url) ?? []).joined(separator: "\n").utf8)
        let key = runtimeAnswer { out, capacity in
            kodosi_canvas_link(
                link, UInt(link.count), home, UInt(home.count), files, UInt(files.count), tabs, UInt(tabs.count), out, capacity,
            )
        }
        return key.flatMap { shown(String(decoding: $0, as: UTF8.self)) }
    }
}

public enum CanvasSection: String, CaseIterable, Identifiable, Sendable {
    case files, browser, screen
    #if os(macOS)
        case code
    #endif

    public var id: String {
        rawValue
    }
}

public struct CanvasOpen: Decodable, Equatable, Sendable {
    public let key: String
    public let at: UInt64
}

/// What people drew on a thing, for as long as a stroke is left.
public struct CanvasMarks: Decodable, Equatable, Sendable {
    let key: String
    /// When somebody began to draw there.
    let at: UInt64
    /// Somebody has them open now.
    let open: Bool
}

public enum CanvasShown: Equatable, Identifiable, Sendable {
    case item(CanvasItem)
    case browser(CanvasBrowser)
    case screen
    #if os(macOS)
        case code
        public static let codeKey = "code"
    #endif

    public static let browserKey = "browser"
    public static let screenKey = "screen"

    public var key: String {
        switch self {
        case let .item(item): item.key
        case .browser: Self.browserKey
        case .screen: Self.screenKey
        #if os(macOS)
            case .code: Self.codeKey
        #endif
        }
    }

    public var id: String {
        key
    }

    public var section: CanvasSection {
        switch self {
        case .item: .files
        case .browser: .browser
        case .screen: .screen
        #if os(macOS)
            case .code: .code
        #endif
        }
    }

    /// The page that the browser shows.
    public var address: String? {
        guard case let .browser(browser) = self, let page = browser.activeTab?.url, !page.isEmpty else { return nil }
        return page
    }

    /// A person can draw on what it shows, and send that to the agent. `opens` says which files open in a viewer.
    public func takesMarks(opens: (CanvasItem.View) -> Bool) -> Bool {
        switch self {
        case let .item(item): !item.missing && (item.isPage || item.kind == .picture || item.view.map(opens) == true)
        case let .browser(browser): browser.state == .awake
        case .screen: false
        #if os(macOS)
            case .code: false
        #endif
        }
    }

    /// The start of a question about this thing, with the words a person selected, for who works in this folder. The
    /// runtime writes it, so that every app asks alike and nothing hidden reaches an agent's terminal.
    public func question(about words: String?, in folder: String?) -> String {
        let (folder, key, page, said) = (Array((folder ?? "").utf8), Array(key.utf8), Array((address ?? "").utf8), Array((words ?? "").utf8))
        let asked = runtimeAnswer { out, capacity in
            kodosi_canvas_question(folder, UInt(folder.count), key, UInt(key.count), page, UInt(page.count), said, UInt(said.count), out, capacity)
        }
        return String(decoding: asked ?? Data(), as: UTF8.self)
    }
}

public struct CanvasItem: Decodable, Equatable, Identifiable, Sendable {
    public enum Kind: String, Decodable, Sendable { case page, picture, pdf, document, sheet, presentation }
    public enum View: String, Decodable, Sendable { case docx, xlsx, pptx, pdf, text }

    public let key: String
    /// Where the file is, if it moved.
    private let recoveredPath: String?
    public let name: String
    public let kind: Kind
    @OrEmpty public private(set) var hasPreview: Bool
    public let view: View?
    public let revision: UInt64
    public let bytes: UInt64
    public let changed: UInt64
    @OrEmpty public private(set) var missing: Bool

    public var id: String {
        key
    }

    public var filePath: String {
        recoveredPath ?? key
    }

    /// An app shows it as a page: its own, or the one that its computer writes for it.
    public var isPage: Bool {
        kind == .page || hasPreview
    }
}

public enum CanvasError: LocalizedError, Equatable {
    case unreadable

    public var errorDescription: String? {
        String(localized: "Kodosi got a canvas answer it cannot read.", bundle: .module)
    }
}
