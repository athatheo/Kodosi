import CoreTransferable
import KodosiBridge
import KodosiDesign
import SwiftUI
import UniformTypeIdentifiers

extension UTType {
    nonisolated static let kodosiSession = UTType(exportedAs: "com.kodosi.session")
    nonisolated static let kodosiFolder = UTType(exportedAs: "com.kodosi.folder")
}

struct SessionDrag: Codable, Transferable {
    let sessionId: String

    @MainActor static var current: String?
    @MainActor static var fromSidebar = false

    static var transferRepresentation: some TransferRepresentation {
        CodableRepresentation(contentType: .kodosiSession)
    }

    @MainActor static func starting(_ sessionId: String, fromSidebar: Bool) -> SessionDrag {
        FolderDrag.current = nil
        FolderDrag.computerId = nil
        current = sessionId
        self.fromSidebar = fromSidebar
        return SessionDrag(sessionId: sessionId)
    }
}

struct FolderDrag: Codable, Transferable {
    let folderId: String

    @MainActor static var current: String?
    @MainActor static var computerId: String?

    static var transferRepresentation: some TransferRepresentation {
        CodableRepresentation(contentType: .kodosiFolder)
    }

    @MainActor static func starting(_ folderId: String, computerId: String) -> FolderDrag {
        SessionDrag.current = nil
        SessionDrag.fromSidebar = false
        current = folderId
        self.computerId = computerId
        return FolderDrag(folderId: folderId)
    }
}

struct FolderDragPreview: View {
    @Environment(\.theme) private var theme
    let group: SessionFolderGroup

    var body: some View {
        HStack(spacing: 7) {
            Image(icon: .folder.fill).font(scaled: 11, weight: .medium).foregroundStyle(theme.colors.inkMuted)
            Text(group.name).appTextStyle(.subhead).foregroundStyle(theme.colors.ink).lineLimit(1)
        }
        .padding(.leading, 10).padding(.trailing, 13).frame(height: 30)
        .raised(Radius.lg, fill: theme.colors.lifted, elevation: .floating)
    }
}

struct SessionDragPreview: View {
    @Environment(\.theme) private var theme
    let session: RuntimeSession

    var body: some View {
        HStack(spacing: 8) {
            AgentMark(session: session, size: 20, activity: session.mark(rested: .awake))
            Text(session.name).appTextStyle(.subhead).foregroundStyle(theme.colors.ink).lineLimit(1)
        }
        .padding(.leading, 8).padding(.trailing, 13).frame(height: 34)
        .raised(Radius.lg, fill: theme.colors.lifted, elevation: .floating)
    }
}

extension View {
    @ContentBuilder
    func sessionDrag(_ session: RuntimeSession, when enabled: Bool = true, fromSidebar: Bool = false) -> some View {
        if enabled {
            draggable(SessionDrag.starting(session.id, fromSidebar: fromSidebar)) { SessionDragPreview(session: session) }
        } else {
            self
        }
    }

    @ContentBuilder
    func folderDrag(_ group: SessionFolderGroup, computerId: String, when enabled: Bool) -> some View {
        if enabled {
            draggable(FolderDrag.starting(group.id, computerId: computerId)) { FolderDragPreview(group: group) }
        } else {
            self
        }
    }

    func projectDrop(_ projectId: String, deps: AppDependencies, targeted: Binding<Bool>) -> some View {
        dropDestination(for: SessionDrag.self) { items, _ in
            guard let id = items.first?.sessionId else { return false }
            return deps.share(id, with: projectId)
        } isTargeted: { targeted.wrappedValue = $0 }
    }
}
