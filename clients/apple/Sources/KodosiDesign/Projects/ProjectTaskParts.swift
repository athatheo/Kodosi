import KodosiBridge
import SwiftUI

public struct ProjectTaskChips: View {
    let task: ProjectTask
    let repositories: [ProjectRepository]
    let terminal: RuntimeSession?

    public init(task: ProjectTask, repositories: [ProjectRepository], terminal: RuntimeSession?) {
        self.task = task
        self.repositories = repositories.filter { task.repositoryIds.contains($0.id) }
        self.terminal = terminal
    }

    public var body: some View {
        let note = task.closed ? task.note.flatMap { $0.isEmpty ? nil : $0 } : nil
        if !repositories.isEmpty || task.issue != nil || terminal != nil || note != nil {
            FlowLayout(spacing: 5) {
                ForEach(repositories) { Tag(text: $0.name, symbol: .repository) }
                if let issue = task.issue {
                    Tag(text: "#\(issue.number)", symbol: .issue)
                }
                if let terminal {
                    Tag(text: terminal.name, symbol: .terminal, tone: terminal.working ? .accent : .neutral)
                }
                if let note {
                    Tag(text: note, symbol: .quote, tone: .ready)
                }
            }
        }
    }
}

public struct ProjectTaskTitle: View {
    @Environment(\.theme) private var theme
    let task: ProjectTask
    let lines: Int?

    public init(task: ProjectTask, lines: Int?) {
        self.task = task
        self.lines = lines
    }

    public var body: some View {
        Text(task.title)
            .appTextStyle(.body)
            .fontWeight(.medium)
            .foregroundStyle(task.closed ? theme.colors.inkMuted : theme.colors.ink)
            .strikethrough(task.closed, color: theme.colors.inkFaint)
            .multilineTextAlignment(.leading)
            .lineLimit(lines)
    }
}

public struct ProjectTaskDescription: View {
    #if os(iOS)
        private static let lineSpacing: CGFloat = 2
    #else
        private static let lineSpacing: CGFloat = 2.5
    #endif

    @Environment(\.theme) private var theme
    let text: String

    public init(text: String) {
        self.text = text
    }

    public var body: some View {
        Text(PersonWords.runs(of: text).marked(code: theme.colors.ink.opacity(0.08)))
            .appTextStyle(.body)
            .lineSpacing(Self.lineSpacing)
            .foregroundStyle(theme.colors.inkMuted)
            .tint(theme.colors.accentStrong)
            .textSelection(.enabled)
            .fixedSize(horizontal: false, vertical: true)
    }
}

public struct ProjectTaskLaneTitle: View {
    public enum Lane: Sendable {
        case upForGrabs
        case inProgress
    }

    @Environment(\.theme) private var theme
    let lane: Lane
    let count: Int

    public init(_ lane: Lane, count: Int) {
        self.lane = lane
        self.count = count
    }

    public var body: some View {
        HStack(spacing: 6) {
            Group {
                switch lane {
                case .upForGrabs: Text("Up for grabs", bundle: .module)
                case .inProgress: Text("In progress", bundle: .module)
                }
            }
            .appTextStyle(.subhead)
            .foregroundStyle(theme.colors.inkMuted)
            Text(count, format: .number)
                .appTextStyle(.footnote)
                .monospacedDigit()
                .foregroundStyle(theme.colors.inkFaint)
        }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }
}

public struct ProjectDoneTasksKey: View {
    #if os(iOS)
        private static let height: CGFloat = 32
    #else
        private static let height: CGFloat = 20
    #endif

    @Environment(\.theme) private var theme
    @ScaledMetric(relativeTo: .subheadline) private var disclosure: CGFloat = 8
    let state: ProjectViewState
    let count: Int
    let identifier: String

    public init(state: ProjectViewState, count: Int, identifier: String) {
        self.state = state
        self.count = count
        self.identifier = identifier
    }

    public var body: some View {
        Button {
            withAnimation(theme.motion.spring) { state.showsDone.toggle() }
        } label: {
            HStack(spacing: 6) {
                Image(icon: .disclosure)
                    .font(scaled: disclosure, weight: .bold)
                    .rotationEffect(.degrees(state.showsDone ? 90 : 0))
                Text("Done", bundle: .module).appTextStyle(.subhead)
                Text(count, format: .number).appTextStyle(.footnote).monospacedDigit()
                Spacer(minLength: 0)
            }
            .foregroundStyle(theme.colors.inkMuted)
            .frame(minHeight: Self.height)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityValue(state.showsDone ? Text("Shown", bundle: .module) : Text("Hidden", bundle: .module))
        .accessibilityIdentifier(identifier)
    }
}

public extension View {
    func projectTaskMarker(_ shown: Bool) -> some View {
        modifier(ProjectTaskMarker(shown: shown))
    }
}

private struct ProjectTaskMarker: ViewModifier {
    @Environment(\.theme) private var theme
    let shown: Bool

    func body(content: Content) -> some View {
        content.overlay(alignment: .leading) {
            if shown {
                Capsule().fill(theme.colors.accent).frame(width: 3).padding(.vertical, 12).padding(.leading, -1)
            }
        }
    }
}
