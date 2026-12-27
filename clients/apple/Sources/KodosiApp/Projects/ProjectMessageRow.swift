import KodosiBridge
import KodosiDesign
import SwiftUI

struct ProjectMessageRow: View {
    @Environment(AppCore.self) private var app
    @Environment(\.theme) private var theme
    @Environment(\.openURL) private var openURL
    @Environment(\.personActions) private var personActions
    @Environment(\.reportContent) private var reportContent
    let projectId: String
    let message: ProjectMessage
    let pending: Bool
    let previous: ProjectMessage?
    let next: ProjectMessage?
    let targets: [MentionTarget]
    @State private var madeTasks = 0
    @State private var confirmingDelete = false
    #if os(macOS)
        @State private var hovered = false
    #else
        @Environment(\.messageWords) private var messageWords
    #endif

    private var date: Date? {
        ProjectDates.parse(message.createdAt)
    }

    private func reportMessage() {
        reportContent(.projectMessage(project: projectId, item: message.id), message.text)
    }

    private var isMine: Bool {
        app.projects.isOwn(message)
    }

    private var author: ProjectMemberEntry? {
        app.projects.otherAuthor(of: message, in: projectId)
    }

    private var terminal: RuntimeSession? {
        message.terminalId.flatMap(app.sessions.session)
    }

    private var startsGroup: Bool {
        ProjectDates.startsGroup(message, after: previous)
    }

    var body: some View {
        VStack(spacing: 0) {
            // The day of the first message stands in the head of the page.
            if let previous, ProjectDates.startsDay(message, after: previous), let date {
                DayDivider(date: date)
            }
            Group {
                if message.deleted {
                    Text("Message deleted")
                        .italic()
                        .appTextStyle(.footnote)
                        .foregroundStyle(theme.colors.inkFaint)
                        .frame(maxWidth: .infinity, alignment: isMine ? .trailing : .leading)
                        .padding(.leading, isMine ? 0 : 38)
                        .padding(.trailing, isMine ? 4 : 0)
                } else if isMine {
                    mine
                } else {
                    theirs
                }
            }
            .padding(.top, startsGroup ? 12 : 3)
            #if os(macOS)
                .overlay(alignment: .topTrailing) {
                    if hovered, !message.deleted, !pending {
                        keys.offset(y: startsGroup ? 2 : -10).transition(.opacity.combined(with: .scale(scale: 0.94, anchor: .trailing)))
                    }
                }
            #endif
        }
        #if os(macOS)
        .contentShape(Rectangle())
        .onHover { hovered = $0 }
        .animation(theme.motion.hover, value: hovered)
        .transition(AnyTransition.rise)
        #else
        .accessibilityActions {
            if !message.deleted, !pending {
                Button("Make a task", action: makeTask)
            }
        }
        .sensoryFeedback(.success, trigger: madeTasks)
        #endif
        .accessibilityIdentifier("project.message.\(AccessibilityIdentifier.token(message.id))")
        .confirmationDialog("Delete this message?", isPresented: $confirmingDelete, titleVisibility: .visible) {
            Button("Delete message", role: .destructive, action: delete)
        } message: { Text("Everyone in the project sees that a message was deleted.") }
    }

    private var words: some View {
        MessageText(text: message.text, targets: targets)
            .appTextStyle(.body)
            .lineSpacing(2)
            .foregroundStyle(theme.colors.ink)
            .tint(theme.colors.accentStrong)
        #if os(macOS)
            .textSelection(.enabled)
        #endif
    }

    private var mine: some View {
        HStack(spacing: 0) {
            Spacer(minLength: 56)
            #if os(macOS)
                words.bubble()
                    .overlay(alignment: .bottomLeading) {
                        if let date {
                            MessageTime(date: date, pending: pending)
                                .fixedSize()
                                .opacity(pending || hovered ? 1 : 0)
                                .allowsHitTesting(false)
                                .padding(.trailing, 6)
                                .frame(width: 0, alignment: .trailing)
                        }
                    }
            #else
                VStack(alignment: .trailing, spacing: 3) {
                    words.bubble()
                        .contentShape(.contextMenuPreview, BubbleShape())
                        .contextMenu { if !pending { menu } }
                    if let date, next.map({ ProjectDates.startsGroup($0, after: message) }) ?? true {
                        MessageTime(date: date, pending: pending).padding(.trailing, 4)
                    }
                }
            #endif
        }
    }

    private var theirs: some View {
        let mentioned = Mentions.mentionsSelf(message.text, targets: targets)
        return HStack(alignment: .top, spacing: 10) {
            ZStack(alignment: .top) {
                if startsGroup {
                    face.accessibilityHidden(true)
                }
                #if os(macOS)
                    if !startsGroup, hovered, let date {
                        MessageTime(date: date, pending: pending).lineLimit(1).fixedSize().padding(.top, 3)
                    }
                #endif
            }
            .frame(width: 28, height: startsGroup ? 28 : 1, alignment: .top)
            VStack(alignment: .leading, spacing: 4) {
                if startsGroup {
                    header
                }
                words.frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .padding(.horizontal, mentioned ? 8 : 0)
        .padding(.vertical, mentioned ? 6 : 0)
        .background {
            if mentioned {
                RoundedRectangle(cornerRadius: Radius.md, style: .continuous).fill(theme.colors.accentSoft.opacity(0.6))
            }
        }
        #if os(iOS)
        .contentShape(.contextMenuPreview, RoundedRectangle(cornerRadius: Radius.md, style: .continuous))
        .contextMenu { menu }
        #endif
    }

    @ContentBuilder
    private var face: some View {
        if message.agent != nil {
            AgentMark(kind: AgentKind(agentName: message.agent, program: terminal?.program), size: 28,
                      activity: terminal?.mark(rested: .awake) ?? .awake)
        } else {
            PersonAvatar(name: message.authorName, key: message.authorId, size: 28)
        }
    }

    private var header: some View {
        let handle = app.projects.member(message.authorId, in: projectId)?.handle
        return FlowLayout(spacing: 6) {
            Text(message.agent ?? message.authorName).appTextStyle(.subhead).foregroundStyle(theme.colors.ink).lineLimit(1)
            Group {
                if message.agent != nil {
                    Text("for \(message.authorName)")
                } else if let handle {
                    Text(verbatim: "@\(handle)")
                }
            }
            .appTextStyle(.caption).fontWeight(.regular).foregroundStyle(theme.colors.inkFaint).lineLimit(1)
            if let terminal {
                Button { open(terminal) } label: { chip(terminal) }
                    .buttonStyle(PressScaleStyle())
                    .help("Open this session")
                    .accessibilityLabel(Text("Open \(terminal.name)"))
                    .accessibilityIdentifier("project.message.terminal.\(AccessibilityIdentifier.token(message.id))")
            }
            if let date {
                MessageTime(date: date, pending: pending)
            }
        }
    }

    private func chip(_ terminal: RuntimeSession) -> some View {
        HStack(spacing: 4) {
            Image(icon: .terminal).font(scaled: 8, weight: .bold)
            Text(terminal.name).lineLimit(1)
            if let sign = terminal.sign {
                StatusSign(form: sign, size: 9)
            }
        }
        .appTextStyle(.caption)
        .foregroundStyle(theme.colors.inkMuted)
        .padding(.horizontal, 7)
        .controlHeight(18)
        .background(theme.colors.ink.opacity(0.08), in: Capsule())
        .touchTarget(Capsule())
    }

    #if os(macOS)
        private var keys: some View {
            HStack(spacing: 0) {
                IconButton(title: "Copy", symbol: .copy, identifier: "project.message.copy", size: 24) { Pasteboard.copy(message.text) }
                let made = madeTasks > 0
                IconButton(title: made ? "Added to tasks" : "Make this a task", symbol: made ? .check : .tasks,
                           identifier: "project.message.task", size: 24, active: made, action: makeTask)
                    .disabled(made)
                if !pending, !message.deleted {
                    Menu {
                        if let author {
                            Button("Block…", role: .destructive) { personActions.block(author.person) }
                        }
                        if !app.projects.canDelete(message) {
                            Button("Report…", action: reportMessage)
                        } else {
                            Button("Delete message…", role: .destructive) { confirmingDelete = true }
                        }
                    } label: {
                        Image(icon: .more).font(.system(size: 11, weight: .semibold)).foregroundStyle(theme.colors.inkMuted)
                            .frame(width: 24, height: 24).contentShape(Circle())
                    }
                    .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden).fixedSize()
                    .accessibilityLabel(author.map { Text("Options for \($0.personName)") } ?? Text("Message options"))
                    .accessibilityIdentifier("project.message.more")
                }
            }
            .padding(2)
            .raisedCapsule(fill: theme.colors.lifted, elevation: .lifted)
        }
    #else
        @ContentBuilder
        private var menu: some View {
            Button { Pasteboard.copy(message.text) } label: { Label("Copy", icon: .copy) }
            Button { messageWords?.show(message.text, links: openURL) } label: { Label("Select text", icon: .focus) }
            Button(action: makeTask) { Label("Make a task", icon: .tasks) }
            if let terminal {
                Button { open(terminal) } label: { Label("Open \(terminal.name)", icon: .terminal) }
            }
            if app.projects.canDelete(message) {
                Button(role: .destructive) { confirmingDelete = true } label: { Label("Delete message…", icon: .trash) }
            }
            if let author {
                Button(role: .destructive) { personActions.block(author.person) } label: { Label("Block…", icon: .block) }
            }
            if !app.projects.canDelete(message) {
                Button(action: reportMessage) { Label("Report…", icon: .flag) }
            }
        }
    #endif

    private func open(_ terminal: RuntimeSession) {
        if let link = Mentions.terminalLink(terminal.id) { openURL(link) }
    }

    private func delete() {
        app.commands.attempt { [projects = app.projects] in try await projects.delete(message, in: projectId) }
    }

    private func makeTask() {
        app.commands.attempt { [projects = app.projects] in
            try await projects.makeTask(from: message, in: projectId)
            madeTasks += 1
        }
    }
}
