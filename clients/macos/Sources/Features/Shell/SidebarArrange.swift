import KodosiBridge
import KodosiDesign
import SwiftUI

private let rowSpacing: CGFloat = 2

/// The sessions as the sidebar lists them: the pinned ones, then the others by computer and folder.
struct SidebarListing {
    let pinned: [RuntimeSession]
    let computers: [SessionComputerGroup]

    init(_ sessions: [RuntimeSession], pins: [String]) {
        pinned = pins.compactMap { id in sessions.first { $0.id == id } }
        computers = SessionComputerGroup.groups(sessions, pinned: Set(pins))
    }

    var sessions: [RuntimeSession] {
        pinned + computers.flatMap(\.sessions)
    }
}

extension AppDependencies {
    var sidebarListing: SidebarListing {
        SidebarListing(listedSessions, pins: workbench.pinnedSessionIds)
    }
}

extension [RuntimeSession] {
    /// Puts these sessions in this order in the places that they take, so the others stay where
    /// they are.
    func arranging(_ ids: [String]) -> [RuntimeSession] {
        var seen: Set<String> = []
        let order = ids.filter { seen.insert($0).inserted }
        let moved = Dictionary(filter { seen.contains($0.id) }.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        var next = order.compactMap { moved[$0] }.makeIterator()
        return map { moved[$0.id] == nil ? $0 : next.next() ?? $0 }
    }
}

/// A session dragged over its own list, and the place where it would land.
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

/// Session rows that the person puts in another order by dragging one of them. While a session of
/// the list is dragged over it, the other rows make room for it at the place where it would land.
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
        .onDrop(of: [.kodosiTerminal], delegate: ArrangeDrop(sessions: sessions, height: height, move: $move, arrange: arrange))
        .animation(theme.motion.snappy, value: move)
    }
}

private struct ArrangeDrop: DropDelegate {
    let sessions: [RuntimeSession]
    let height: CGFloat
    @Binding var move: SidebarMove?
    let arrange: ([String]) -> Void

    /// The dragged session, when it is one of a list that it can take another place in.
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

    /// Reads the place from the drop itself, since the list may have changed during the drag. No
    /// `dropExited` follows a drop.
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

    /// The rows share the list's height evenly, so the pointer's height in the list names the place.
    private func landing(_ info: DropInfo) -> SidebarMove? {
        guard let dragged, height > 0 else { return nil }
        let place = Int(info.location.y / (height + rowSpacing) * CGFloat(sessions.count))
        return SidebarMove(sessionId: dragged, place: min(max(place, 0), sessions.count - 1))
    }
}
