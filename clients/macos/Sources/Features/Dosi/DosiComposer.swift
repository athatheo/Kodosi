import KodosiBridge
import KodosiDesign
import SwiftUI

struct DosiComposer: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Binding var focused: Bool
    @Binding var focusRequest: Int

    private var draft: Binding<String> {
        Binding {
            let talk = deps.dosiDictation
            return talk.phase == .off ? deps.dosi.draft : TalkWords.joined(deps.dosi.draft, talk.words)
        } set: { edited in
            deps.dosiDictation.end(keepingWords: false)
            deps.dosi.draft = edited
        }
    }

    private var typed: Bool {
        deps.dosi.draft.contains { !$0.isWhitespace }
            || (deps.dosiDictation.phase != .off && deps.dosiDictation.words.contains { !$0.isWhitespace })
            || !deps.dosi.attachments.isEmpty
    }

    private var canSend: Bool {
        typed && deps.canAskDosi && deps.dosi.attachments.preparing == 0 && !deps.dosi.sending
    }

    private var stops: Bool {
        deps.dosi.busy && deps.dosiDictation.phase == .off && !typed
    }

    var body: some View {
        let dosi = deps.dosi
        let talk = deps.dosiDictation
        let shape = RoundedRectangle(cornerRadius: 20, style: .continuous)
        VStack(alignment: .leading, spacing: 6) {
            DosiQueue(dosi)
            if let session = deps.dosiCanvas, session.hasDesktopRun {
                DesktopStrip(DesktopTools(session, store: deps.canvas))
                    .onChange(of: deps.canvas.watchingWindow(session)) { _, watching in
                        if watching { deps.workbench.showDosiCanvas(on: session.hostDeviceId) }
                    }
            }
            if dosi.state == .connecting {
                DosiConnectionNote(dosi, account: deps.account, connecting: String(localized: "Connecting"))
            }
            DraftAttachmentError(dosi.attachments)
            if !dosi.attachments.isEmpty {
                ChatDraftFiles(dosi.attachments, identifier: "dosi").disabled(dosi.sending)
            }
            if let trouble = talk.trouble {
                TalkTroubleNote(trouble: trouble, identifier: "dosi.dictate") { talk.trouble = nil }
            }
            if talk.phase != .off {
                HStack(spacing: 6) {
                    TalkLevel(level: talk.level, live: talk.phase == .listening)
                    Text(talk.phase == .listening ? DosiFace.Mood.listening.label : String(localized: "Starting"))
                        .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                    if talk.usingSoniox {
                        Text(verbatim: "Soniox").appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                    }
                    Spacer()
                    Button("Cancel") {
                        talk.end(keepingWords: false)
                        focusRequest += 1
                    }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .keyboardShortcut(.cancelAction)
                    .accessibilityIdentifier("dosi.dictate.cancel")
                }
                .padding(.horizontal, 5)
            }
            HStack(alignment: .bottom, spacing: 4) {
                LookingDosiFace(mood: dosi.mood(listening: focused), follows: !dosi.busy && !focused)
                    .fold(FoldPart.face)
                    .frame(width: 30, height: 30)
                DosiInput(String(localized: "Ask Dosi"), text: draft, focused: $focused, focusRequest: focusRequest, enabled: deps.canAskDosi, submit: send) {
                    if talk.phase == .off {
                        deps.workbench.closeDosi()
                    } else {
                        talk.end(keepingWords: false)
                    }
                }
                .pastesFiles(dosi.attachments, focused: focused && deps.canAskDosi && !dosi.sending)
                .arrive(delay: talk.phase == .off ? 0.12 : 0, rise: 0)
                ChatAttachKey(dosi.attachments, enabled: deps.canAskDosi && !dosi.sending, identifier: "dosi.attach")
                    .id(ObjectIdentifier(dosi.attachments))
                if let session = deps.dosiCanvas, session.kind == .local, session.hasPrivateDesktop, !deps.canvas.watchingWindow(session) {
                    TakeoverKey(DesktopTools(session, store: deps.canvas))
                }
                action
            }
            .takesFiles(dosi.attachments, enabled: deps.canAskDosi && !dosi.sending)
            .padding(5)
            .background {
                RaisedBackground(shape: shape, fill: theme.colors.lifted, elevation: focused ? .lifted : .resting)
                    .fold(FoldPart.box)
            }
            .overlay {
                shape.strokeBorder(theme.colors.accent.mix(with: theme.colors.lifted, by: 0.5), lineWidth: 1.5)
                    .opacity(focused ? 1 : 0)
            }
            .contentShape(shape)
            .onTapGesture { focusRequest += 1 }
        }
        .padding(.horizontal, 10).padding(.bottom, 10).padding(.top, 6)
        .task { await talk.findAvailable() }
        .animation(theme.motion.snappy, value: typed)
        .animation(theme.motion.snappy, value: stops)
        .animation(theme.motion.spring, value: dosi.queued.map(\.id))
        .animation(theme.motion.hover, value: focused)
    }

    private func send() {
        guard canSend else { return }
        let talk = deps.dosiDictation
        if talk.phase == .listening, talk.usingSoniox, !talk.words.isEmpty {
            talk.send()
            return
        }
        talk.end()
        deps.sendToDosi()
    }

    @ContentBuilder
    private var action: some View {
        let talk = deps.dosiDictation
        if talk.phase != .off {
            let heard = !talk.words.isEmpty
            HStack(spacing: 4) {
                StopKey(tint: theme.colors.accent, label: Text("Stop dictation")) {
                    talk.end()
                    focusRequest += 1
                }
                .tip("Stop dictation")
                .accessibilityIdentifier("dosi.dictate.stop")
                TalkSendKey(
                    enabled: canSend,
                    waiting: talk.sendAsked != nil,
                    quietSince: canSend ? talk.quietSince : nil,
                    identifier: "dosi.send",
                    action: heard ? talk.send : send,
                )
                .tip("Send")
            }
            .transition(AnyTransition.pop)
        } else {
            HStack(spacing: 4) {
                if talk.available, deps.canAskDosi, !deps.talkingToWindow {
                    IconButton(title: "Dictate message", symbol: .mic, identifier: "dosi.dictate", size: 30, action: deps.dictateToDosi)
                        .accessibilityAddTraits(.startsMediaSession)
                        .disabled(deps.listener.busy)
                        .transition(AnyTransition.pop)
                }
                if stops {
                    StopKey { deps.dosi.stop() }
                        .tip(deps.settings.shortcuts.keys(for: .stopDosi).first.map { Text("Stop (\($0.label))") } ?? Text("Stop"))
                        .accessibilityIdentifier("dosi.stop")
                        .transition(AnyTransition.pop)
                } else if typed || !talk.available || !deps.canAskDosi {
                    SendKey(enabled: canSend, action: send)
                        .tip("Send").accessibilityLabel(Text("Send")).accessibilityIdentifier("dosi.send")
                        .transition(AnyTransition.pop)
                }
            }
        }
    }
}

struct DosiVoiceKeys: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme

    var body: some View {
        let talk = deps.dosiDictation
        if deps.canAskDosi || (deps.listener.busy && deps.listener.target == nil) {
            HStack(spacing: 2) {
                MeetingKey()
                if talk.phase != .off {
                    StopKey(tint: theme.colors.accent, label: Text("Stop dictation")) {
                        talk.end()
                        deps.workbench.askDosi()
                    }
                    .tip("Stop dictation")
                    .accessibilityIdentifier("dosi.dictate.stop")
                } else if talk.available, !deps.talkingToWindow {
                    IconButton(title: "Dictate message", symbol: .mic, identifier: "dosi.dictate", size: 30, action: deps.dictateToDosi)
                        .accessibilityAddTraits(.startsMediaSession)
                        .disabled(deps.listener.busy)
                }
            }
            .task { await talk.findAvailable() }
        }
    }
}
