import KodosiBridge
import KodosiDesign
import SwiftUI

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

    func applied(to sessions: [RuntimeSession]) -> [RuntimeSession] {
        guard let lifted = sessions.first(where: { $0.id == sessionId }) else { return sessions }
        var arranged = sessions.filter { $0.id != sessionId }
        arranged.insert(lifted, at: min(place, arranged.count))
        return arranged
    }
}

struct ArrangedRows<Row: View>: View {
    @Environment(\.theme) private var theme
    let sessions: [RuntimeSession]
    let arrange: ([String]) -> Void
    @ContentBuilder let row: (RuntimeSession) -> Row
    @State private var move: SidebarMove?
    @State private var height: CGFloat = 0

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
        .contentShape(Rectangle())
        .onGeometryChange(for: CGFloat.self, of: \.size.height) { height = $0 }
        .onDrop(of: [.kodosiSession], delegate: ArrangeDrop(sessions: sessions, height: height, move: $move, arrange: arrange))
        .animation(theme.motion.snappy, value: move)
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
        move = nil
        guard let landing = landing(info) else { return false }
        let arranged = landing.applied(to: sessions).map(\.id)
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
        guard let dragged, height > 0 else { return nil }
        let place = Int(info.location.y / (height + rowSpacing) * CGFloat(sessions.count))
        return SidebarMove(sessionId: dragged, place: min(max(place, 0), sessions.count - 1))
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

struct ArrangedFolders<FolderContent: View>: View {
    @Environment(\.theme) private var theme
    let computerId: String
    let folders: [SessionFolderGroup]
    let arrange: ([String]) -> Void
    @ContentBuilder let content: (SessionFolderGroup, _ first: Bool) -> FolderContent
    @State private var move: FolderMove?
    @State private var heights: [String: CGFloat] = [:]

    private var namedFolders: [SessionFolderGroup] {
        folders.filter { $0.directory != nil }
    }

    private var trailingFolders: [SessionFolderGroup] {
        folders.filter { $0.directory == nil }
    }

    var body: some View {
        let shown = (move?.applied(to: namedFolders) ?? namedFolders) + trailingFolders
        VStack(alignment: .leading, spacing: rowSpacing) {
            ForEach(shown) { group in
                let lifted = move?.folderId == group.id
                VStack(alignment: .leading, spacing: rowSpacing) {
                    content(group, group.id == shown.first?.id)
                }
                .opacity(lifted ? 0 : 1)
                .overlay { DropSlot(radius: Radius.md, shown: lifted) }
                .onGeometryChange(for: CGFloat.self, of: \.size.height) { heights[group.id] = $0 }
            }
        }
        .contentShape(Rectangle())
        .onDrop(
            of: [.kodosiFolder],
            delegate: ArrangeFolderDrop(
                computerId: computerId, folders: namedFolders, heights: heights, move: $move, arrange: arrange,
            ),
        )
        .animation(theme.motion.snappy, value: move)
    }
}

private struct ArrangeFolderDrop: DropDelegate {
    let computerId: String
    let folders: [SessionFolderGroup]
    let heights: [String: CGFloat]
    @Binding var move: FolderMove?
    let arrange: ([String]) -> Void

    private var dragged: String? {
        guard FolderDrag.computerId == computerId, folders.count > 1,
              let id = FolderDrag.current, folders.contains(where: { $0.id == id })
        else { return nil }
        return id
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
        move = nil
        FolderDrag.current = nil
        FolderDrag.computerId = nil
        guard let target else { return false }
        let arranged = target.applied(to: folders).map(\.id)
        if arranged != folders.map(\.id) {
            arrange(arranged)
        }
        return true
    }

    private func follow(_ info: DropInfo) {
        guard let landing = landing(info), move != landing else { return }
        move = landing
    }

    private func landing(_ info: DropInfo) -> FolderMove? {
        guard let dragged else { return nil }
        let others = folders.filter { $0.id != dragged }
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
}
