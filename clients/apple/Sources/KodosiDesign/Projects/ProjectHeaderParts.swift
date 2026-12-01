import KodosiBridge
import SwiftUI

public struct ProjectFacts: View {
    @Environment(\.theme) private var theme
    @ScaledMetric(relativeTo: .caption) private var lock: CGFloat = 8
    let people: Int?
    let sessions: Int

    public init(people: Int?, sessions: Int) {
        self.people = people
        self.sessions = sessions
    }

    public var body: some View {
        HStack(spacing: 5) {
            Image(icon: .lock.fill).font(scaled: lock, weight: .semibold)
            Text(verbatim: [people.map(Counted.people), Counted.sessions(sessions)].compactMap(\.self).joined(separator: " · "))
        }
        .appTextStyle(.caption)
        .fontWeight(.regular)
        .foregroundStyle(theme.colors.inkFaint)
        .lineLimit(1)
    }
}

public extension DockItem {
    static func projectTasks(id: Int, tasks: [ProjectTask], fresh: Bool) -> DockItem {
        let open = tasks.count { !$0.closed }
        return DockItem(
            id: id, title: String(localized: "Tasks", bundle: .module), symbol: .tasks, count: open,
            progress: tasks.isEmpty ? nil : Double(tasks.count - open) / Double(tasks.count), fresh: fresh,
        )
    }
}
