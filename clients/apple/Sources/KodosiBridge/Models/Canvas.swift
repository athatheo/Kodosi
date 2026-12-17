import CoreGraphics
import Foundation
import KodosiKit

public struct CanvasScreen: Decodable, Equatable, Sendable {
    public let shared: Bool
}

public struct Canvas: Decodable, Equatable, Sendable {
    public let items: [CanvasItem]
    public let browser: CanvasBrowser?
    public let screen: CanvasScreen?
    public let desktopRevision: UInt64?
    public let open: CanvasOpen?
    public let change: CanvasOpen?
    public let home: String

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        items = try container.decodeIfPresent([CanvasItem].self, forKey: .items) ?? []
        browser = try container.decodeIfPresent(CanvasBrowser.self, forKey: .browser)
        screen = try container.decodeIfPresent(CanvasScreen.self, forKey: .screen)
        desktopRevision = try container.decodeIfPresent(UInt64.self, forKey: .desktopRevision)
        open = try container.decodeIfPresent(CanvasOpen.self, forKey: .open)
        change = try container.decodeIfPresent(CanvasOpen.self, forKey: .change)
        home = try container.decodeIfPresent(String.self, forKey: .home) ?? ""
    }

    private enum CodingKeys: String, CodingKey { case items, browser, screen, desktopRevision, open, change, home }

    public var shown: [CanvasShown] {
        items.map(CanvasShown.item) + (browser.map { [CanvasShown.browser($0)] } ?? []) + (screen == nil ? [] : [.screen])
    }

    public var newest: CanvasShown? {
        shown.max { $0.changed < $1.changed }
    }

    public var files: [CanvasItem] {
        items.reversed()
    }

    public var sections: [CanvasSection] {
        (items.isEmpty ? [] : [.files]) + (browser == nil ? [] : [.browser]) + (screen == nil ? [] : [.screen])
    }

    public func changed(of section: CanvasSection) -> UInt64? {
        switch section {
        case .files: items.map(\.changed).max()
        case .browser: browser?.changed
        case .screen: screen == nil ? nil : CanvasShown.screen.changed
        }
    }

    public func shown(_ key: String) -> CanvasShown? {
        shown.first { $0.key == key }
    }

    public func shown(by tool: DosiTool, in folder: String? = nil) -> CanvasShown? {
        guard tool.action == .show, let target = tool.target else { return nil }
        switch target.kind {
        case .file:
            guard tool.status == .done, !target.value.isEmpty else { return nil }
            let files = items.filter { !$0.missing && $0.key != CanvasShown.browserKey && $0.key != CanvasShown.screenKey }
            if let exact = files.first(where: { $0.key == target.value }) {
                return .item(exact)
            }
            if let folder, !folder.isEmpty {
                let normalized = target.value.replacingOccurrences(of: "\\", with: "/")
                let trimmed = normalized.hasPrefix("./") ? String(normalized.dropFirst(2)) : normalized
                let segments = trimmed.split(separator: "/")
                if !trimmed.isEmpty, !trimmed.hasPrefix("/"), !segments.contains(".."), !segments.contains(".") {
                    let base = folder.replacingOccurrences(of: "\\", with: "/").trimmingCharacters(in: CharacterSet(charactersIn: "/"))
                    let prefix = folder.hasPrefix("/") ? "/\(base)" : base
                    let candidate = "\(prefix)/\(trimmed)"
                    if let joined = files.first(where: { $0.key.replacingOccurrences(of: "\\", with: "/") == candidate }) {
                        return .item(joined)
                    }
                }
            }
            let named = files.filter { $0.name == target.value }
            return named.count == 1 ? .item(named[0]) : nil
        case .url: return browser.map(CanvasShown.browser)
        case .tool where target.value == CanvasShown.browserKey: return browser.map(CanvasShown.browser)
        case .tool: return screen == nil ? nil : .screen
        default: return nil
        }
    }

    public func opened(by link: String) -> CanvasShown? {
        let link = Array(link.utf8)
        let home = Array(home.utf8)
        let files = Array(items.map(\.key).joined(separator: "\n").utf8)
        let tabs = Array((browser?.tabs.map(\.url) ?? []).joined(separator: "\n").utf8)
        var key = [UInt8](repeating: 0, count: 4096)
        func find() -> Int {
            Int(kodosi_canvas_link(
                link, UInt(link.count), home, UInt(home.count), files, UInt(files.count), tabs, UInt(tabs.count),
                &key, UInt(key.count),
            ))
        }
        var length = find()
        if length > key.count {
            key = [UInt8](repeating: 0, count: length)
            length = find()
        }
        guard (1 ... key.count).contains(length) else { return nil }
        return shown(String(decoding: key.prefix(length), as: UTF8.self))
    }
}

public enum CanvasSection: String, Identifiable, Sendable {
    case files, browser, screen

    public var id: String {
        rawValue
    }
}

public struct CanvasOpen: Decodable, Equatable, Sendable {
    public let key: String
    public let at: UInt64
}

public enum CanvasShown: Equatable, Identifiable, Sendable {
    case item(CanvasItem)
    case browser(CanvasBrowser)
    case screen

    public static let browserKey = "browser"
    public static let screenKey = "screen"

    public var key: String {
        switch self {
        case let .item(item): item.key
        case .browser: Self.browserKey
        case .screen: Self.screenKey
        }
    }

    public var id: String {
        key
    }

    public var changed: UInt64 {
        switch self {
        case let .item(item): item.changed
        case let .browser(browser): browser.changed
        case .screen: 0
        }
    }

    public var section: CanvasSection {
        switch self {
        case .item: .files
        case .browser: .browser
        case .screen: .screen
        }
    }
}

public struct CanvasItem: Decodable, Equatable, Identifiable, Sendable {
    public enum Kind: String, Decodable, Sendable { case page, picture, pdf, document, sheet, presentation }
    public enum View: String, Decodable, Sendable { case docx, xlsx, pptx, pdf, text }

    public let key: String
    public let filePath: String
    public let name: String
    public let kind: Kind
    public let view: View?
    public let revision: UInt64
    public let bytes: UInt64
    public let changed: UInt64
    public let missing: Bool

    public var id: String {
        key
    }

    public init(key: String, name: String, kind: Kind, view: View? = nil, revision: UInt64, bytes: UInt64, changed: UInt64,
                missing: Bool = false)
    {
        self.key = key
        filePath = key
        self.name = name
        self.kind = kind
        self.view = view
        self.revision = revision
        self.bytes = bytes
        self.changed = changed
        self.missing = missing
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        key = try container.decode(String.self, forKey: .key)
        filePath = try container.decodeIfPresent(String.self, forKey: .recoveredPath) ?? key
        name = try container.decode(String.self, forKey: .name)
        kind = try container.decode(Kind.self, forKey: .kind)
        view = try container.decodeIfPresent(View.self, forKey: .view)
        revision = try container.decode(UInt64.self, forKey: .revision)
        bytes = try container.decode(UInt64.self, forKey: .bytes)
        changed = try container.decode(UInt64.self, forKey: .changed)
        missing = try container.decodeIfPresent(Bool.self, forKey: .missing) ?? false
    }

    private enum CodingKeys: String, CodingKey { case key, recoveredPath, name, kind, view, revision, bytes, changed, missing }
}

public struct CanvasBrowser: Decodable, Equatable, Sendable {
    public enum State: String, Decodable, Sendable { case starting, awake, asleep }

    public let state: State
    public let changed: UInt64
    public let tabs: [BrowserTab]
    public let getting: Int?
    public let doing: BrowserDoing?
    public let highlight: BrowserHighlight?
    public let problem: String?
    public let ownSignIns: Bool

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        state = try container.decode(State.self, forKey: .state)
        changed = try container.decode(UInt64.self, forKey: .changed)
        tabs = try container.decodeIfPresent([BrowserTab].self, forKey: .tabs) ?? []
        getting = try container.decodeIfPresent(Int.self, forKey: .getting)
        doing = try container.decodeIfPresent(BrowserDoing.self, forKey: .doing)
        highlight = try container.decodeIfPresent(BrowserHighlight.self, forKey: .highlight)
        problem = try container.decodeIfPresent(String.self, forKey: .problem)
        ownSignIns = try container.decodeIfPresent(Bool.self, forKey: .ownSignIns) ?? false
    }

    private enum CodingKeys: String, CodingKey { case state, changed, tabs, getting, doing, highlight, problem, ownSignIns }

    public var activeTab: BrowserTab? {
        tabs.first(where: \.active)
    }
}

public struct BrowserTab: Decodable, Equatable, Identifiable, Sendable {
    public let id: String
    public let title: String
    public let url: String
    public let active: Bool
}

public struct BrowserDoing: Decodable, Equatable, Sendable {
    public enum Kind: String, Decodable, Sendable { case open, click, type, scroll, read, wait, other }

    public struct Point: Decodable, Equatable, Sendable {
        public let x: Int
        public let y: Int
    }

    public let agent: String
    public let kind: Kind
    public let point: Point?
}

public struct BrowserHighlight: Decodable, Equatable, Sendable {
    public let agent: String
    public let x: Int
    public let y: Int
    public let width: Int
    public let height: Int
    public let at: UInt64
}

public struct BrowserStatus: Equatable, Sendable {
    public struct Source: Decodable, Hashable, Sendable {
        public let name: String
        public let browser: String
        public let protected: Bool

        public init(name: String, browser: String, protected: Bool) {
            self.name = name
            self.browser = browser
            self.protected = protected
        }
    }

    public let sources: [Source]
    public let sites: Int
    public let engine: String?
    public let getting: Int?
    public let formPredictions: Bool
    public let crossSiteCookies: Bool
    public let adblock: Bool
    public let excludedHosts: [String]

    public init(sources: [Source], sites: Int, engine: String?, getting: Int?, formPredictions: Bool,
                crossSiteCookies: Bool, adblock: Bool = true, excludedHosts: [String] = [])
    {
        self.sources = sources
        self.sites = sites
        self.engine = engine
        self.getting = getting
        self.formPredictions = formPredictions
        self.crossSiteCookies = crossSiteCookies
        self.adblock = adblock
        self.excludedHosts = excludedHosts
    }
}

public enum CanvasError: LocalizedError, Equatable {
    case unreadable

    public var errorDescription: String? {
        String(localized: "Kodosi got a canvas answer it cannot read.", bundle: .module)
    }
}

enum BrowserMessage: Decodable, Sendable {
    case motion([BrowserWindow.Pointer])
    case snapshot(BrowserWindow, pointers: [BrowserWindow.Pointer], copied: String?, icons: [String: String])

    init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        if container.contains(.motion) {
            self = try .motion(container.decode([BrowserWindow.Pointer].self, forKey: .motion))
        } else {
            self = try .snapshot(
                BrowserWindow(from: decoder),
                pointers: container.decode([BrowserWindow.Pointer].self, forKey: .pointers),
                copied: container.decodeIfPresent(String.self, forKey: .copied),
                icons: container.decodeIfPresent([String: String].self, forKey: .icons) ?? [:],
            )
        }
    }

    private enum CodingKeys: String, CodingKey { case motion, pointers, copied, icons }
}

public struct BrowserWindow: Decodable, Equatable, Sendable {
    public struct Pointer: Decodable, Equatable, Identifiable, Sendable {
        public let viewer: String
        public let person: String
        public let name: String
        public let x: Double
        public let y: Double

        public var id: String {
            viewer
        }
    }

    public struct MenuItem: Decodable, Equatable, Sendable {
        public let label: String
        public let enabled: Bool
        public let chosen: Bool
    }

    public struct Menu: Decodable, Equatable, Sendable {
        public let id: Int
        public let x: Double
        public let y: Double
        public let items: [MenuItem]
        public let context: MenuContext?
    }

    public struct MenuContext: Decodable, Equatable, Sendable {
        public static let copySelection = 0
        public static let copyLink = 1

        public let selection: String
        public let link: String?

        public var words: String? {
            selection.isEmpty ? link : selection
        }
    }

    public enum DialogKind: String, Decodable, Sendable { case alert, confirm, prompt, beforeunload }

    public struct Dialog: Decodable, Equatable, Sendable {
        public let kind: DialogKind
        public let message: String
        public let text: String
    }

    public struct Chooser: Decodable, Equatable, Sendable {
        public let id: String
        public let several: Bool
    }

    public struct Download: Decodable, Equatable, Identifiable, Sendable {
        public let id: String
        private let name: String
        private let path: String
        public let done: Bool

        public var fileName: String {
            done && !path.isEmpty ? HostPath.folderName(path) : name
        }

        public func localFile(in session: RuntimeSession) -> URL? {
            guard session.kind == .local, done, path.hasPrefix("/") else { return nil }
            return URL(filePath: path)
        }
    }

    public struct Adblock: Decodable, Equatable, Sendable {
        public let enabled: Bool
        public let paused: Bool

        public init(enabled: Bool = true, paused: Bool = false) {
            self.enabled = enabled
            self.paused = paused
        }
    }

    public struct Tab: Decodable, Equatable, Identifiable, Sendable {
        public let id: String
        public let title: String
        public let address: String
        public let active: Bool
        public let loading: Bool
        public let blocked: Int

        public init(id: String, title: String, address: String, active: Bool, loading: Bool, blocked: Int = 0) {
            self.id = id
            self.title = title
            self.address = address
            self.active = active
            self.loading = loading
            self.blocked = blocked
        }

        public init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: CodingKeys.self)
            id = try container.decode(String.self, forKey: .id)
            title = try container.decode(String.self, forKey: .title)
            address = try container.decode(String.self, forKey: .address)
            active = try container.decode(Bool.self, forKey: .active)
            loading = try container.decode(Bool.self, forKey: .loading)
            blocked = try container.decodeIfPresent(Int.self, forKey: .blocked) ?? 0
        }

        private enum CodingKeys: String, CodingKey { case id, title, address, active, loading, blocked }
    }

    public var tabs: [Tab] = []
    public var selection: UInt32?
    public var width = 0
    public var height = 0
    public var shape = ""
    public var menu: Menu?
    public var dialog: Dialog?
    public var chooser: Chooser?
    public var downloads: [Download] = []
    public var layer: UInt32?
    public var adblock = Adblock()

    public var size: CGSize {
        CGSize(width: width, height: height)
    }

    public init() {}

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tabs = try container.decodeIfPresent([Tab].self, forKey: .tabs) ?? []
        selection = try container.decodeIfPresent(UInt32.self, forKey: .selection)
        width = try container.decode(Int.self, forKey: .width)
        height = try container.decode(Int.self, forKey: .height)
        shape = try container.decode(String.self, forKey: .shape)
        menu = try container.decodeIfPresent(Menu.self, forKey: .menu)
        dialog = try container.decodeIfPresent(Dialog.self, forKey: .dialog)
        chooser = try container.decodeIfPresent(Chooser.self, forKey: .chooser)
        downloads = try container.decodeIfPresent([Download].self, forKey: .downloads) ?? []
        layer = try container.decodeIfPresent(UInt32.self, forKey: .layer)
        adblock = try container.decodeIfPresent(Adblock.self, forKey: .adblock) ?? Adblock()
    }

    private enum CodingKeys: String, CodingKey {
        case tabs, selection, width, height, shape, menu, dialog, chooser, downloads, layer, adblock
    }
}

public enum BrowserInput: Encodable, Equatable, Sendable {
    case viewer(ViewerInput)
    case cancelInput
    case open(String)
    case back, forward, reload
    case tab(String)
    case newTab
    case closeTab(String)
    case choose(menu: Int, choice: Int?)
    case dialog(accept: Bool, text: String?)
    case files([String], chooser: String)
    case adblock(enabled: Bool, site: Bool)

    public func encode(to encoder: any Encoder) throws {
        if case let .viewer(input) = self {
            try input.encode(to: encoder)
            return
        }
        var container = encoder.container(keyedBy: Field.self)
        switch self {
        case .viewer:
            break
        case .cancelInput:
            try container.encode("cancelInput", forKey: .kind)
        case let .open(address):
            try container.encode("open", forKey: .kind)
            try container.encode(address, forKey: .address)
        case .back:
            try container.encode("back", forKey: .kind)
        case .forward:
            try container.encode("forward", forKey: .kind)
        case .reload:
            try container.encode("reload", forKey: .kind)
        case let .tab(id):
            try container.encode("tab", forKey: .kind)
            try container.encode(id, forKey: .id)
        case .newTab:
            try container.encode("newTab", forKey: .kind)
        case let .closeTab(id):
            try container.encode("closeTab", forKey: .kind)
            try container.encode(id, forKey: .id)
        case let .choose(menu, choice):
            try container.encode("choose", forKey: .kind)
            try container.encode(menu, forKey: .menu)
            try container.encodeIfPresent(choice, forKey: .choice)
        case let .dialog(accept, text):
            try container.encode("dialog", forKey: .kind)
            try container.encode(accept, forKey: .accept)
            try container.encodeIfPresent(text, forKey: .text)
        case let .files(paths, chooser):
            try container.encode(chooser, forKey: .chooser)
            try container.encode("files", forKey: .kind)
            try container.encode(paths, forKey: .paths)
        case let .adblock(enabled, site):
            try container.encode("adblock", forKey: .kind)
            try container.encode(enabled, forKey: .enabled)
            try container.encode(site, forKey: .site)
        }
    }

    private enum Field: String, CodingKey {
        case kind, text, address, id, menu, choice, accept, paths, chooser, enabled, site
    }
}

public enum BrowserAct: Equatable, Sendable {
    case wake

    var json: JSONValue {
        switch self {
        case .wake: .object(["do": .string("wake")])
        }
    }
}
