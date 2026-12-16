import KodosiBridge
import SwiftUI
#if os(macOS)
    import KodosiLinks
#else
    import UIKit
#endif

struct ChatTalkArea<Composer: View>: View {
    let talk: ChatTalk
    let chat: SessionChat
    let stop: () -> Void
    let edit: () -> Void
    let send: () -> Void
    @ContentBuilder let composer: Composer

    var body: some View {
        if let trouble = talk.trouble {
            TalkTroubleNote(trouble: trouble, identifier: "chat.talk") { talk.trouble = nil }
                .transition(AnyTransition.rise)
        }
        if talk.phase == .off {
            composer.transition(.opacity)
        } else {
            if !talk.turn.words.isEmpty || chat.typed {
                ChatTalkBubble(typed: chat.draft, words: talk.turn.words, edit: edit)
                    .transition(AnyTransition.rise)
            }
            ChatTalkBar(talk: talk, chat: chat, stop: stop, send: send)
                .transition(.opacity)
        }
    }
}

extension SessionChat {
    var typed: Bool {
        draft.contains { !$0.isWhitespace }
    }
}

extension View {
    func talking(_ talk: ChatTalk, in chat: SessionChat, sent: @escaping () -> Void) -> some View {
        modifier(ChatTalkLife(talk: talk, chat: chat, sent: sent))
    }
}

private struct ChatTalkLife: ViewModifier {
    @Environment(\.theme) private var theme
    @Environment(\.scenePhase) private var scenePhase
    let talk: ChatTalk
    let chat: SessionChat
    let sent: () -> Void

    func body(content: Content) -> some View {
        content
            .animation(theme.motion.snappy, value: talk.phase == .off)
            .animation(theme.motion.spring, value: talk.turn.words.isEmpty)
            .animation(theme.motion.fade, value: talk.trouble)
            .onChange(of: talk.sent) { _, _ in sent() }
            .onChange(of: chat.replyTarget) { _, _ in talk.end() }
            .onChange(of: scenePhase) { _, phase in
                if phase == .background {
                    talk.end()
                }
            }
            .onDisappear { talk.end() }
    }
}

public struct TalkKey: View {
    @Environment(\.theme) private var theme
    let enabled: Bool
    let identifier: String
    let action: () -> Void

    public init(enabled: Bool, identifier: String = "chat.talk", action: @escaping () -> Void) {
        self.enabled = enabled
        self.identifier = identifier
        self.action = action
    }

    public var body: some View {
        Button(action: action) {
            Image(icon: .mic).font(.system(size: 14, weight: .medium))
                .foregroundStyle(enabled ? theme.colors.inkMuted : theme.colors.inkFaint)
                .frame(width: 30, height: 30)
                .contentShape(Circle())
                .touchTarget()
        }
        .buttonStyle(PressScaleStyle())
        .disabled(!enabled)
        .tip(Text("Talk", bundle: .module))
        .accessibilityLabel(Text("Talk", bundle: .module))
        .accessibilityAddTraits(.startsMediaSession)
        .accessibilityIdentifier(identifier)
    }
}

private struct ChatTalkBar: View {
    @Environment(\.theme) private var theme
    let talk: ChatTalk
    let chat: SessionChat
    let stop: () -> Void
    let send: () -> Void

    var body: some View {
        let heard = !talk.turn.words.isEmpty
        let sendable = (heard || chat.unsent) && chat.canWrite
        HStack(spacing: 6) {
            HStack(spacing: 8) {
                TalkLevel(level: talk.level, live: talk.phase == .listening)
                status(answers: sendable && talk.holds)
                    .appTextStyle(.body).foregroundStyle(theme.colors.inkMuted).lineLimit(1)
                    .contentTransition(.opacity)
            }
            .padding(.leading, 10).padding(.vertical, 7)
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.updatesFrequently)
            if talk.usingSoniox {
                Text(verbatim: "Soniox").appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
            }
            StopKey(tint: theme.colors.accent, label: Text("Stop talking", bundle: .module), action: stop)
                .tip(Text("Stop talking", bundle: .module))
                .accessibilityIdentifier("chat.talk.stop")
            TalkSendKey(enabled: sendable, waiting: talk.turn.sendAsked != nil,
                        quietSince: talk.holds ? nil : talk.turn.quietSince, action: heard ? talk.send : send)
        }
        .composerField(focused: true)
        .animation(theme.motion.fade, value: talk.holds)
        .animation(theme.motion.fade, value: talk.phase)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("chat.talk.bar")
    }

    private func status(answers: Bool) -> Text {
        if answers {
            #if os(iOS)
                Text("Tap Send to answer", bundle: .module)
            #else
                Text("Click Send to answer", bundle: .module)
            #endif
        } else if talk.phase == .listening {
            Text("Listening", bundle: .module)
        } else {
            Text("Getting ready", bundle: .module)
        }
    }
}

private struct ChatTalkBubble: View {
    @Environment(\.theme) private var theme
    let typed: String
    let words: TalkWords
    let edit: () -> Void

    private var message: String {
        TalkWords.joined(typed.trimmingCharacters(in: .whitespacesAndNewlines), words.text)
    }

    var body: some View {
        HStack(spacing: 0) {
            Spacer(minLength: 56)
            HeightLimit(168) {
                ViewThatFits(in: .vertical) {
                    spoken
                    SteadyScrollView { spoken }.defaultScrollAnchor(.bottom).scrollIndicators(.hidden)
                }
            }
            .projectBubble()
            .contentShape(Rectangle())
            .onTapGesture(perform: edit)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text("Your message, not sent yet", bundle: .module))
        .accessibilityValue(Text(verbatim: message))
        .accessibilityAddTraits(.isButton)
        .accessibilityAction(.default, edit)
        .accessibilityIdentifier("chat.talk.words")
    }

    private var spoken: some View {
        let message = message
        let unsettled = words.text.count - words.settled.count
        var text = AttributedString(String(message.dropLast(unsettled)))
        text.foregroundColor = theme.colors.ink
        var tail = AttributedString(String(message.suffix(unsettled)))
        tail.foregroundColor = theme.colors.inkFaint
        text.append(tail)
        return Text(text).appTextStyle(.body).lineSpacing(2)
    }
}

private struct HeightLimit: Layout {
    let limit: CGFloat

    init(_ limit: CGFloat) {
        self.limit = limit
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache _: inout ()) -> CGSize {
        subviews.first?.sizeThatFits(limited(proposal)) ?? .zero
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache _: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: limited(proposal))
    }

    private func limited(_ proposal: ProposedViewSize) -> ProposedViewSize {
        ProposedViewSize(width: proposal.width, height: min(proposal.height ?? limit, limit))
    }
}

public struct TalkLevel: View {
    @Environment(\.theme) private var theme
    let level: Double
    let live: Bool
    private static let profile: [Double] = [0.55, 0.85, 1, 0.75, 0.5]

    public init(level: Double, live: Bool) {
        self.level = level
        self.live = live
    }

    public var body: some View {
        HStack(spacing: 2) {
            ForEach(Self.profile.indices, id: \.self) { index in
                Capsule().fill(live ? theme.colors.ink : theme.colors.inkFaint)
                    .frame(width: 2.5, height: 3 + 13 * (live ? level : 0) * Self.profile[index])
            }
        }
        .frame(width: 22, height: 18)
        .animation(theme.motion.snappy, value: level)
        .animation(theme.motion.fade, value: live)
        .accessibilityHidden(true)
    }
}

public struct TalkSendKey: View {
    @Environment(\.theme) private var theme
    let enabled: Bool
    let waiting: Bool
    let quietSince: Date?
    let identifier: String
    let action: () -> Void
    @State private var filled = 0.0
    private static let ringDelay: TimeInterval = 0.8

    public init(enabled: Bool, waiting: Bool, quietSince: Date?, identifier: String = "chat.talk.send", action: @escaping () -> Void) {
        self.enabled = enabled
        self.waiting = waiting
        self.quietSince = quietSince
        self.identifier = identifier
        self.action = action
    }

    private var countingFrom: Date? {
        enabled && !waiting ? quietSince : nil
    }

    public var body: some View {
        SendKey(enabled: enabled, working: waiting, action: action)
            .overlay {
                Circle().trim(from: 0, to: filled)
                    .rotation(.degrees(-90))
                    .stroke(theme.colors.accent, style: StrokeStyle(lineWidth: 2, lineCap: .round))
                    .padding(-4)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }
            .task(id: countingFrom) { await fill(from: countingFrom) }
            .accessibilityLabel(Text("Send", bundle: .module))
            .accessibilityIdentifier(identifier)
    }

    private func fill(from quietSince: Date?) async {
        var instant = Transaction()
        instant.disablesAnimations = true
        withTransaction(instant) { filled = 0 }
        guard let quietSince else { return }
        let delay = quietSince.addingTimeInterval(Self.ringDelay).timeIntervalSinceNow
        if delay > 0 {
            try? await Task.sleep(for: .seconds(delay))
        }
        guard !Task.isCancelled else { return }
        let left = quietSince.addingTimeInterval(TalkTurn.pause).timeIntervalSinceNow
        if theme.motion.reduced || left <= 0 {
            withTransaction(instant) { filled = 1 }
        } else {
            withAnimation(.linear(duration: left)) { filled = 1 }
        }
    }
}

public enum TalkTrouble: Equatable, Sendable {
    case microphone, unsupported, failed
    case speech(String)
}

public struct TalkTroubleNote: View {
    let trouble: TalkTrouble
    let identifier: String
    let dismiss: () -> Void

    public init(trouble: TalkTrouble, identifier: String, dismiss: @escaping () -> Void) {
        self.trouble = trouble
        self.identifier = identifier
        self.dismiss = dismiss
    }

    public var body: some View {
        CautionNote(message: message, lines: 3, identifier: "\(identifier).trouble", dismiss: dismiss) {
            if trouble == .microphone, let settings = URL(string: Self.microphoneSettings) {
                #if os(macOS)
                    IconButton(title: "Open System Settings", bundle: .module, symbol: .settings, identifier: "\(identifier).settings", size: 24) {
                        ExternalOpen.open(settings)
                        dismiss()
                    }
                #else
                    Button {
                        UIApplication.shared.open(settings)
                        dismiss()
                    } label: {
                        Text("Open Settings", bundle: .module)
                    }
                    .buttonStyle(.kodosi(.tinted, size: .small))
                    .accessibilityIdentifier("\(identifier).settings")
                #endif
            }
        }
    }

    private var message: String {
        switch trouble {
        case .microphone: microphoneMessage
        case .unsupported: String(localized: "This device can't turn your speech into text.", bundle: .module)
        case .failed: String(localized: "Kodosi couldn't start listening.", bundle: .module)
        case let .speech(message): message
        }
    }

    #if os(iOS)
        private static let microphoneSettings = UIApplication.openSettingsURLString

        private var microphoneMessage: String {
            String(localized: "Allow the microphone for Kodosi in Settings.", bundle: .module)
        }

    #else
        private static let microphoneSettings = "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_Microphone"

        private var microphoneMessage: String {
            String(localized: "Allow the microphone for Kodosi in System Settings.", bundle: .module)
        }

    #endif
}
