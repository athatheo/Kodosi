import KodosiBridge
import KodosiDesign
import SwiftUI

struct DosiComposer: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.horizontalSizeClass) private var width
    let focus: MessageFocus
    @State private var sent = 0

    private var stops: Bool {
        model.dosi.status.busy && !model.dosi.typed
    }

    private var canSend: Bool {
        model.dosi.complete && model.reachesDosi(on: model.dosiComputer, withFiles: !model.dosi.attachments.isEmpty)
    }

    var body: some View {
        @Bindable var dosi = model.dosi
        let talk = model.dosiTalk
        let talks = talk.phase != .off
        let connected = dosi.status.takesMessages
        let computer = model.dosiComputer
        let chooses = computer.map { model.dosiComputers.count > 1 || model.dosiAway($0) } ?? true
        VStack(alignment: .leading, spacing: 8) {
            DosiQueue(dosi)
            if let session = model.dosiCanvas, session.window != nil {
                DesktopStrip(DesktopTools(session, store: model.sessions.canvas))
            }
            DosiConnectionNote(dosi, account: model.account)
                .transition(.opacity)
            if connected, chooses {
                ZStack(alignment: .leading) {
                    if computer != nil || !model.dosiComputers.isEmpty {
                        DosiComputerMenu(computer: computer)
                            .disabled(talks || dosi.sending)
                            .transition(.opacity)
                    } else {
                        Label("Turn on Dosi in Kodosi Settings on one of your computers.", icon: .machines)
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
                DosiTalkBar(turn: talk.turn(thinking: dosi.mood()), level: talk.level, soniox: talk.usingSoniox, end: talk.end)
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
        .animation(theme.motion.spring, value: dosi.queued.map(\.id))
        .animation(theme.motion.snappy, value: canSend)
        .animation(theme.motion.snappy, value: talks)
        .animation(theme.motion.hover, value: focus.isFocused)
        .animation(theme.motion.fade, value: connected)
        .animation(theme.motion.fade, value: computer == nil)
        .animation(theme.motion.snappy, value: chooses)
        .animation(theme.motion.fade, value: talk.trouble)
        .animation(theme.motion.fade, value: talk.available)
        .sensoryFeedback(.impact(weight: .light), trigger: sent)
        .task { await talk.findAvailable() }
        .onChange(of: model.talkGranted, initial: true) { model.talkAsWanted() }
    }

    private func field(connected: Bool, computer: DosiComputer?) -> some View {
        @Bindable var dosi = model.dosi
        return HStack(alignment: .bottom, spacing: 4) {
            DosiFace(mood: dosi.mood(listening: focus.isFocused), size: 24)
                .frame(width: 34, height: 34)
            DosiInput(String(localized: "Ask Dosi"), text: $dosi.draft, focus: focus, enabled: connected, submit: send)
            ChatAttachKey(dosi.attachments, enabled: connected && !dosi.sending, identifier: "dosi.attach")
                .id(ObjectIdentifier(dosi.attachments))
            if model.dosiTalk.available, computer != nil, !model.talkingToWindow {
                TalkKey(enabled: model.dosiTalkComputer != nil, identifier: "dosi.talk", action: model.talkWithDosi)
                    .frame(width: 34, height: 34)
                    .transition(AnyTransition.pop)
            }
            if stops {
                StopKey(size: 34) { model.dosi.stop() }
                    .accessibilityIdentifier("dosi.stop")
                    .disabled(dosi.status.state == .stopping)
                    .transition(AnyTransition.pop)
            } else if dosi.typed || !model.dosiTalk.available || computer == nil {
                SendKey(enabled: canSend, working: dosi.sending, size: 34, action: send)
                    .accessibilityLabel(Text("Send"))
                    .accessibilityIdentifier("dosi.send")
                    .transition(AnyTransition.pop)
            }
        }
        .composerField(focus)
    }

    private func send() {
        guard canSend else { return }
        model.sendToDosi { sent += 1 }
        if width == .compact {
            focus.lower()
        }
    }
}

struct DosiComputerMenu: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    let computer: DosiComputer?

    var body: some View {
        let away = computer.map(model.dosiAway) ?? false
        let choose = Text("Choose a computer", tableName: "Share")
        Menu {
            Picker(selection: Binding { computer?.device } set: { device in
                model.dosiComputers.first { $0.device == device }.map(model.dosi.pick)
            }) {
                if computer == nil {
                    choose.tag(nil as String?).disabled(true)
                }
                ForEach(model.dosiComputers) { choice in
                    let away = model.dosiAway(choice)
                    Label {
                        name(choice, away: away)
                    } icon: {
                        Image(icon: away ? .offline : .computer(model.power.system(of: choice.device)))
                    }
                    .tag(choice.device as String?)
                }
            } label: {
                EmptyView()
            }
        } label: {
            HStack(spacing: 6) {
                if let computer {
                    Image(icon: .computer(model.power.system(of: computer.device))).imageScale(.small)
                    Text(verbatim: computer.name).lineLimit(1)
                } else {
                    choose
                }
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
        .accessibilityValue(computer.map { name($0, away: away) } ?? choose)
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
