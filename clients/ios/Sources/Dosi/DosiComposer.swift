import KodosiBridge
import KodosiDesign
import SwiftUI

struct DosiComposer: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.horizontalSizeClass) private var width
    var focused: FocusState<Bool>.Binding
    @State private var sent = 0

    private var typed: Bool {
        model.dosi.draft.contains { !$0.isWhitespace } || !model.dosi.attachments.isEmpty
    }

    private var stops: Bool {
        model.dosi.busy && !typed
    }

    private var canSend: Bool {
        guard let computer = model.dosiComputer else { return false }
        return typed && model.dosiConnected && model.dosi.attachments.preparing == 0 && !model.dosi.sending &&
            (model.dosi.attachments.isEmpty || model.dosiTakesFiles(on: computer))
    }

    var body: some View {
        @Bindable var dosi = model.dosi
        let talk = model.dosiTalk
        let talks = talk.phase != .off
        let connected = model.dosiConnected
        let computer = model.dosiComputer
        let chooses = computer.map { model.dosiComputers.count > 1 || model.dosiAway($0) } ?? true
        VStack(alignment: .leading, spacing: 8) {
            DosiQueue(dosi)
            if !connected || chooses {
                ZStack(alignment: .leading) {
                    if !connected {
                        ProgressCaption(text: String(localized: "Connecting…"))
                            .accessibilityIdentifier("dosi.connecting")
                            .transition(.opacity)
                    } else if let computer {
                        DosiComputerMenu(computer: computer)
                            .disabled(talks || dosi.sending)
                            .transition(.opacity)
                    } else {
                        Label("Open Kodosi on one of your computers to talk with Dosi.", icon: .machines)
                            .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                            .padding(.horizontal, 12).padding(.vertical, 9)
                            .raised(Radius.md, fill: theme.colors.raised)
                            .accessibilityIdentifier("dosi.noComputer")
                            .transition(.opacity)
                    }
                }
                .transition(.opacity)
            }
            if let trouble = talk.trouble {
                TalkTroubleNote(trouble: trouble, identifier: "dosi.talk") { talk.trouble = nil }
                    .transition(AnyTransition.rise)
            }
            if talks {
                DosiTalking(talk: talk, mood: dosi.mood())
                    .transition(.opacity)
            } else {
                DraftAttachmentError(dosi.attachments)
                if !dosi.attachments.isEmpty {
                    ChatDraftFiles(dosi.attachments, identifier: "dosi").disabled(dosi.sending)
                    if let computer, !model.dosiTakesFiles(on: computer) {
                        DosiFileConnectionNote()
                    }
                }
                field(connected: connected, computer: computer).transition(.opacity)
            }
        }
        .takesFiles(dosi.attachments, enabled: !talks && !dosi.sending && connected)
        .padding(.horizontal, 12)
        .padding(.top, 6)
        .padding(.bottom, 8)
        .frame(maxWidth: 760)
        .frame(maxWidth: .infinity)
        .animation(theme.motion.snappy, value: stops)
        .animation(theme.motion.snappy, value: canSend)
        .animation(theme.motion.snappy, value: talks)
        .animation(theme.motion.hover, value: focused.wrappedValue)
        .animation(theme.motion.fade, value: connected)
        .animation(theme.motion.fade, value: computer == nil)
        .animation(theme.motion.snappy, value: chooses)
        .animation(theme.motion.fade, value: talk.trouble)
        .animation(theme.motion.fade, value: talk.available)
        .sensoryFeedback(.impact(weight: .light), trigger: sent)
        .task { await talk.findAvailable() }
        .onChange(of: model.talkGranted && connected && computer != nil && talk.available, initial: true) { _, starts in
            if starts, let computer {
                model.talkAsWanted(with: computer)
            }
        }
        .onChange(of: connected && computer != nil) { _, can in
            if !can {
                talk.end()
            }
        }
    }

    private func field(connected: Bool, computer: DosiComputer?) -> some View {
        @Bindable var dosi = model.dosi
        return HStack(alignment: .bottom, spacing: 4) {
            DosiFace(mood: dosi.mood(listening: focused.wrappedValue), size: 24)
                .frame(width: 34, height: 34)
            DosiInput(String(localized: "Ask Dosi"), text: $dosi.draft, focused: focused, enabled: connected, submit: send)
            ChatAttachKey(dosi.attachments, enabled: connected && !dosi.sending, identifier: "dosi.attach")
                .id(ObjectIdentifier(dosi.attachments))
            if stops {
                if model.dosiTalk.available, let computer {
                    TalkKey(enabled: connected, identifier: "dosi.talk") { model.talkWithDosi(computer) }
                        .frame(width: 34, height: 34)
                        .transition(AnyTransition.pop)
                }
                StopKey(size: 34) { model.dosi.stop() }
                    .accessibilityIdentifier("dosi.stop")
                    .disabled(dosi.state == .stopping)
                    .transition(AnyTransition.pop)
            } else {
                if model.dosiTalk.available, let computer {
                    TalkKey(enabled: connected, identifier: "dosi.talk") { model.talkWithDosi(computer) }
                        .frame(width: 34, height: 34)
                        .transition(AnyTransition.pop)
                }
                if typed || !model.dosiTalk.available || computer == nil {
                    SendKey(enabled: canSend, size: 34, action: send)
                        .accessibilityLabel(Text("Send"))
                        .accessibilityIdentifier("dosi.send")
                        .transition(AnyTransition.pop)
                }
            }
        }
        .composerField(focused: focused.wrappedValue)
    }

    private func send() {
        guard canSend else { return }
        model.sendToDosi { sent += 1 }
        if width == .compact {
            focused.wrappedValue = false
        }
    }
}

private struct DosiTalking: View {
    let talk: DosiTalk
    let mood: DosiFace.Mood

    var body: some View {
        DosiTalkBar(turn: talk.turn(thinking: mood), level: talk.level) { talk.end() }
    }
}

private struct DosiComputerMenu: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    let computer: DosiComputer

    var body: some View {
        let away = model.dosiAway(computer)
        Menu {
            Picker(selection: Binding(get: { computer.device }, set: { model.dosiDevice = $0 })) {
                ForEach(model.dosiComputers) { choice in
                    let away = model.dosiAway(choice)
                    Label {
                        name(choice, away: away)
                    } icon: {
                        Image(icon: away ? .offline : .computer(model.power.system(of: choice.device)))
                    }
                    .tag(choice.device)
                }
            } label: {
                EmptyView()
            }
        } label: {
            HStack(spacing: 6) {
                Image(icon: .computer(model.power.system(of: computer.device))).imageScale(.small)
                Text(verbatim: computer.name).lineLimit(1)
                if away {
                    Image(icon: .offline).imageScale(.small).foregroundStyle(theme.colors.inkFaint)
                }
                Image(icon: .chevrons).imageScale(.small).foregroundStyle(theme.colors.inkFaint)
            }
            .appTextStyle(.footnote).fontWeight(.medium)
            .foregroundStyle(theme.colors.ink)
            .padding(.horizontal, 12).frame(minHeight: 30)
            .background { BezelBackground(shape: Capsule(), fill: theme.buttonFace(), bezel: .quiet) }
            .touchTarget()
        }
        .menuStyle(.button)
        .buttonStyle(PressScaleStyle())
        .accessibilityLabel(Text("Computer"))
        .accessibilityValue(name(computer, away: away))
        .accessibilityIdentifier("dosi.computer")
    }

    private func name(_ computer: DosiComputer, away: Bool) -> Text {
        away ? Text("\(computer.name) is offline") : Text(verbatim: computer.name)
    }
}

private struct DosiFileConnectionNote: View {
    @Environment(\.theme) private var theme

    var body: some View {
        Label { Text("Open Kodosi on the selected computer to send files.", tableName: "Share") } icon: { Image(icon: .offline) }
            .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
    }
}
