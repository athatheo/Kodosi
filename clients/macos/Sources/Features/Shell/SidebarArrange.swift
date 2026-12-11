import KodosiBridge
import KodosiDesign
import SwiftUI
import UniformTypeIdentifiers

private let rowSpacing: CGFloat = 2

struct SidebarListing {
    let pinned: [RuntimeSession]
    let computers: [SessionComputerGroup]

    init(_ sessions: [RuntimeSession], pins: [String], folderOrder: [String], labels: DeviceLabels) {
        pinned = pins.compactMap { id in sessions.first { $0.id == id } }
        computers = SessionComputerGroup.groups(sessions, pinned: Set(pins), folderOrder: folderOrder, hostLabel: labels.host)
    }

    var sessions: [RuntimeSession] {
        pinned + computers.flatMap(\.sessions)
    }
}

extension AppDependencies {
    var sidebarListing: SidebarListing {
        SidebarListing(listedSessions, pins: workbench.pinnedSessionIds, folderOrder: workbench.folderOrder, labels: deviceLabels)
    }
}

extension [RuntimeSession] {
    func arranging(_ ids: [String]) -> [RuntimeSession] {
        var seen: Set<String> = []
        let order = ids.filter { seen.insert($0).inserted }
        let moved = Dictionary(filter { seen.contains($0.id) }.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        var next = order.compactMap { moved[$0] }.makeIterator()
        return map { moved[$0.id] == nil ? $0 : next.next() ?? $0 }
    }
}

struct SidebarMove: Equatable {
    let sessionId: String
    let place: Int

    static func landing(sessionId: String, y: CGFloat, height: CGFloat, count: Int) -> SidebarMove? {
        guard height > 0, count > 1 else { return nil }
        let place = Int(y / (height + rowSpacing) * CGFloat(count))
        return SidebarMove(sessionId: sessionId, place: min(max(place, 0), count - 1))
    }

    func applied(to sessions: [RuntimeSession]) -> [RuntimeSession] {
        guard let lifted = sessions.first(where: { $0.id == sessionId }) else { return sessions }
        var arranged = sessions.filter { $0.id != sessionId }
        arranged.insert(lifted, at: min(place, arranged.count))
        return arranged
    }
}

private struct SessionRowStack<Row: View>: View {
    @Environment(\.theme) private var theme
    let sessions: [RuntimeSession]
    let move: SidebarMove?
    @ContentBuilder let row: (RuntimeSession) -> Row

    var body: some View {
        VStack(alignment: .leading, spacing: rowSpacing) {
            ForEach(move?.applied(to: sessions) ?? sessions) { session in
                let lifted = move?.sessionId == session.id
                row(session)
                    .opacity(lifted ? 0 : 1)
                    .overlay { DropSlot(radius: Radius.md, shown: lifted) }
                    .transition(AnyTransition.rise)
            }
        }
        .animation(theme.motion.snappy, value: move)
    }
}

struct ArrangedRows<Row: View>: View {
    let sessions: [RuntimeSession]
    let arrange: ([String]) -> Void
    @ContentBuilder let row: (RuntimeSession) -> Row
    @State private var move: SidebarMove?
    @State private var height: CGFloat = 0

    var body: some View {
        SessionRowStack(sessions: sessions, move: move, row: row)
            .contentShape(Rectangle())
            .onGeometryChange(for: CGFloat.self, of: \.size.height) { height = $0 }
            .onDrop(of: [.kodosiSession], delegate: ArrangeDrop(sessions: sessions, height: height, move: $move, arrange: arrange))
    }
}

private struct ArrangeDrop: DropDelegate {
    let sessions: [RuntimeSession]
    let height: CGFloat
    @Binding var move: SidebarMove?
    let arrange: ([String]) -> Void

    private var dragged: String? {
        SessionDrag.current.flatMap { id in SessionDrag.fromSidebar && sessions.count > 1 && sessions.contains { $0.id == id } ? id : nil }
    }

    func validateDrop(info _: DropInfo) -> Bool {
        dragged != nil
    }

    func dropEntered(info: DropInfo) {
        follow(info)
    }

    func dropUpdated(info: DropInfo) -> DropProposal? {
        follow(info)
        return DropProposal(operation: .move)
    }

    func dropExited(info _: DropInfo) {
        move = nil
    }

    func performDrop(info: DropInfo) -> Bool {
        let target = move ?? landing(info)
        info.itemProviders(for: [.kodosiSession]).first?.loadDataRepresentation(forTypeIdentifier: UTType.kodosiSession.identifier) { _, _ in }
        withTransaction(Transaction(animation: nil)) {
            move = nil
        }
        SessionDrag.current = nil
        SessionDrag.fromSidebar = false
        guard let target else { return false }
        let arranged = target.applied(to: sessions).map(\.id)
        if arranged != sessions.map(\.id) {
            arrange(arranged)
        }
        return true
    }

    private func follow(_ info: DropInfo) {
        guard let landing = landing(info), move != landing else { return }
        move = landing
    }

    private func landing(_ info: DropInfo) -> SidebarMove? {
        guard let dragged else { return nil }
        return SidebarMove.landing(sessionId: dragged, y: info.location.y, height: height, count: sessions.count)
    }
}

struct FolderMove: Equatable {
    let folderId: String
    let place: Int

    func applied(to folders: [SessionFolderGroup]) -> [SessionFolderGroup] {
        guard let lifted = folders.first(where: { $0.id == folderId }) else { return folders }
        var arranged = folders.filter { $0.id != folderId }
        arranged.insert(lifted, at: min(place, arranged.count))
        return arranged
    }
}

struct ArrangedFolders<Header: View, Row: View>: View {
    @Environment(\.theme) private var theme
    let computerId: String
    let folders: [SessionFolderGroup]
    let collapsed: Set<String>
    let arrangeFolders: ([String]) -> Void
    let arrangeSessions: ([String]) -> Void
    @ContentBuilder let header: (SessionFolderGroup, _ first: Bool) -> Header
    @ContentBuilder let row: (RuntimeSession) -> Row
    @State private var folderMove: FolderMove?
    @State private var sessionMove: SidebarMove?
    @State private var heights: [String: CGFloat] = [:]
    @State private var rowFrames: [String: CGRect] = [:]

    private var namedFolders: [SessionFolderGroup] {
        folders.filter { $0.directory != nil }
    }

    private var trailingFolders: [SessionFolderGroup] {
        folders.filter { $0.directory == nil }
    }

    var body: some View {
        let space = "sidebar.folders.\(computerId)"
        let shown = (folderMove?.applied(to: namedFolders) ?? namedFolders) + trailingFolders
        VStack(alignment: .leading, spacing: rowSpacing) {
            ForEach(shown) { group in
                let lifted = folderMove?.folderId == group.id
                let isCollapsed = group.directory != nil && collapsed.contains(group.id)
                let groupMove = sessionMove.flatMap { move in
                    group.sessions.contains(where: { $0.id == move.sessionId }) ? move : nil
                }
                VStack(alignment: .leading, spacing: rowSpacing) {
                    header(group, group.id == shown.first?.id)
                    if !isCollapsed {
                        SessionRowStack(sessions: group.sessions, move: groupMove, row: row)
                            .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(space)) } action: { rowFrames[group.id] = $0 }
                            .transition(AnyTransition.rise)
                    }
                }
                .opacity(lifted ? 0 : 1)
                .overlay { DropSlot(radius: Radius.md, shown: lifted) }
                .onGeometryChange(for: CGFloat.self, of: \.size.height) { heights[group.id] = $0 }
            }
        }
        .coordinateSpace(.named(space))
        .contentShape(Rectangle())
        .onDrop(
            of: [.kodosiFolder, .kodosiSession],
            delegate: ArrangeFoldersDrop(
                computerId: computerId, folders: folders, namedFolders: namedFolders, collapsed: collapsed,
                heights: heights, rowFrames: rowFrames, folderMove: $folderMove, sessionMove: $sessionMove,
                arrangeFolders: arrangeFolders, arrangeSessions: arrangeSessions,
            ),
        )
        .animation(theme.motion.snappy, value: folderMove)
    }
}

private struct ArrangeFoldersDrop: DropDelegate {
    let computerId: String
    let folders: [SessionFolderGroup]
    let namedFolders: [SessionFolderGroup]
    let collapsed: Set<String>
    let heights: [String: CGFloat]
    let rowFrames: [String: CGRect]
    @Binding var folderMove: FolderMove?
    @Binding var sessionMove: SidebarMove?
    let arrangeFolders: ([String]) -> Void
    let arrangeSessions: ([String]) -> Void

    private func draggedFolder(_ info: DropInfo) -> String? {
        guard info.hasItemsConforming(to: [.kodosiFolder]),
              FolderDrag.computerId == computerId, namedFolders.count > 1,
              let id = FolderDrag.current, namedFolders.contains(where: { $0.id == id })
        else { return nil }
        return id
    }

    private func draggedSession(_ info: DropInfo) -> (id: String, folder: SessionFolderGroup)? {
        guard info.hasItemsConforming(to: [.kodosiSession]),
              SessionDrag.fromSidebar, let id = SessionDrag.current,
              let folder = folders.first(where: {
                  ($0.directory == nil || !collapsed.contains($0.id))
                      && $0.sessions.count > 1
                      && $0.sessions.contains { $0.id == id }
              })
        else { return nil }
        return (id, folder)
    }

    func validateDrop(info: DropInfo) -> Bool {
        draggedFolder(info) != nil || draggedSession(info) != nil
    }

    func dropEntered(info: DropInfo) {
        follow(info)
    }

    func dropUpdated(info: DropInfo) -> DropProposal? {
        DropProposal(operation: follow(info) ? .move : .forbidden)
    }

    func dropExited(info _: DropInfo) {
        folderMove = nil
        sessionMove = nil
    }

    func performDrop(info: DropInfo) -> Bool {
        if let dragged = draggedFolder(info) {
            let target = folderMove ?? folderLanding(info, dragged: dragged)
            info.itemProviders(for: [.kodosiFolder]).first?.loadDataRepresentation(forTypeIdentifier: UTType.kodosiFolder.identifier) { _, _ in }
            withTransaction(Transaction(animation: nil)) {
                folderMove = nil
            }
            FolderDrag.current = nil
            FolderDrag.computerId = nil
            let arranged = target.applied(to: namedFolders).map(\.id)
            if arranged != namedFolders.map(\.id) {
                arrangeFolders(arranged)
            }
            return true
        }
        if let dragged = draggedSession(info) {
            let target = sessionMove ?? sessionLanding(info, dragged: dragged)
            info.itemProviders(for: [.kodosiSession]).first?.loadDataRepresentation(forTypeIdentifier: UTType.kodosiSession.identifier) { _, _ in }
            withTransaction(Transaction(animation: nil)) {
                sessionMove = nil
            }
            SessionDrag.current = nil
            SessionDrag.fromSidebar = false
            guard let target else { return false }
            let arranged = target.applied(to: dragged.folder.sessions).map(\.id)
            if arranged != dragged.folder.sessions.map(\.id) {
                arrangeSessions(arranged)
            }
            return true
        }
        folderMove = nil
        sessionMove = nil
        return false
    }

    @discardableResult
    private func follow(_ info: DropInfo) -> Bool {
        if let dragged = draggedFolder(info) {
            let landing = folderLanding(info, dragged: dragged)
            if folderMove != landing {
                folderMove = landing
            }
            return true
        }
        if let dragged = draggedSession(info), let landing = sessionLanding(info, dragged: dragged) {
            if sessionMove != landing {
                sessionMove = landing
            }
            return true
        }
        if folderMove != nil {
            folderMove = nil
        }
        if sessionMove != nil {
            sessionMove = nil
        }
        return false
    }

    private func folderLanding(_ info: DropInfo, dragged: String) -> FolderMove {
        let others = namedFolders.filter { $0.id != dragged }
        var y: CGFloat = 0
        for (index, folder) in others.enumerated() {
            let h = max(heights[folder.id] ?? 32, 24)
            if info.location.y < y + h / 2 {
                return FolderMove(folderId: dragged, place: index)
            }
            y += h + rowSpacing
        }
        return FolderMove(folderId: dragged, place: others.count)
    }

    private func sessionLanding(_ info: DropInfo, dragged: (id: String, folder: SessionFolderGroup)) -> SidebarMove? {
        guard let frame = rowFrames[dragged.folder.id],
              info.location.y >= frame.minY - 32, info.location.y <= frame.maxY + 24
        else { return nil }
        let clampedY = min(max(info.location.y - frame.minY, 0), frame.height)
        return SidebarMove.landing(
            sessionId: dragged.id,
            y: clampedY,
            height: frame.height,
            count: dragged.folder.sessions.count,
        )
    }
}
