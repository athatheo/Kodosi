import KodosiBridge
import SwiftUI

public extension CanvasShown {
    var title: String {
        if case let .item(item) = self { item.name } else { section.title }
    }

    var symbol: KodosiIcon {
        if case let .item(item) = self { item.kind.symbol } else { section.symbol }
    }
}

public extension CanvasItem.Kind {
    var symbol: KodosiIcon {
        switch self {
        case .page: .docRich
        case .picture: .picture
        case .pdf: .doc
        case .document: .liveDoc
        case .sheet: .sheet
        case .presentation: .presentation
        }
    }

    var label: String {
        switch self {
        case .page: String(localized: "Page", bundle: .module)
        case .picture: String(localized: "Picture", bundle: .module)
        case .pdf: String(localized: "PDF", bundle: .module)
        case .document: String(localized: "Document", bundle: .module)
        case .sheet: String(localized: "Sheet", bundle: .module)
        case .presentation: String(localized: "Presentation", bundle: .module)
        }
    }
}

public extension CanvasItem {
    var label: String {
        view == .text ? String(localized: "Text", bundle: .module) : kind.label
    }
}

public extension CanvasSection {
    var title: String {
        switch self {
        case .files: String(localized: "Files", bundle: .module)
        case .browser: String(localized: "Browser", bundle: .module)
        case .screen: String(localized: "Screen", bundle: .module)
        #if os(macOS)
            case .code: String(localized: "Code (Canvas)", defaultValue: "Code", bundle: .module)
        #endif
        }
    }

    var symbol: KodosiIcon {
        switch self {
        case .files: .stack
        case .browser: .browserA
        case .screen: CanvasSymbol.screen
        #if os(macOS)
            case .code: .code
        #endif
        }
    }
}

public enum CanvasSymbol {
    public static let addFile = KodosiIcon.docAdd
    public static let screen = KodosiIcon.display
}

public extension RuntimeSession {
    var asked: AgentKind? {
        isDosi ? nil : AgentKind(program: program)
    }

    /// Who takes the questions here.
    internal var askedName: String {
        isDosi ? "Dosi" : AgentKind(program: program).label
    }

    var askTitle: String {
        isDosi || AgentKind(program: program).isAgent ? String(localized: "Ask \(askedName) about this", bundle: .module)
            : String(localized: "Ask about this", bundle: .module)
    }
}
