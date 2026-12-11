import AppKit
import KodosiDesign
import SwiftUI

struct DosiListenKey: View {
    @Environment(AppDependencies.self) private var deps
    @State private var choosing = false
    @State private var epoch: UInt64 = 0

    var body: some View {
        let listener = deps.listener
        IconButton(
            title: listener.busy ? "Stop listening" : "Record meeting", symbol: .listen, identifier: "dosi.listen",
            active: listener.busy, open: choosing,
        ) {
            if listener.busy {
                listener.stop()
            } else {
                deps.dosiDictation.end()
                epoch = deps.accountEpoch
                choosing = true
            }
        }
        .kodosiPopover(isPresented: $choosing, arrowEdge: .top, alignment: .trailing) {
            DosiListenStart { source in
                choosing = false
                guard deps.accountEpoch == epoch, deps.canAskDosi else { return }
                deps.workbench.openDosi()
                listener.start(source)
            }
        }
        .onChange(of: deps.accountEpoch) { choosing = false }
    }
}

private struct DosiListenStart: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let start: (CallListenSource) -> Void
    @State private var sources: [CallListenSource] = []
    @State private var chosen: CallListenSource.Kind?
    @State private var acknowledged: CallListenSource.Kind?

    var body: some View {
        @Bindable var listener = deps.listener
        let offered = sources + [.everything, .room]
        let choice = chosen ?? sources.first(where: \.playing)?.kind
        let selected = offered.first { $0.kind == choice }
        VStack(alignment: .leading, spacing: 10) {
            Text("Listen to a call or meeting").appTextStyle(.headline).foregroundStyle(theme.colors.ink)
            VStack(alignment: .leading, spacing: 1) {
                ForEach(offered) { source in
                    row(source, selected: choice == source.kind)
                }
            }
            if CallListener.languages.count > 1 {
                Picker("Language", selection: $listener.language) {
                    ForEach(CallListener.languages, id: \.self) { code in
                        Text(verbatim: Locale.current.localizedString(forIdentifier: code)?.localizedCapitalized ?? code).tag(code)
                    }
                }
                .pickerStyle(.menu).fixedSize()
                .accessibilityIdentifier("dosi.listen.language")
            }
            Toggle(isOn: $listener.notes) { Text("Write notes at the end") }
                .toggleStyle(TickStyle())
                .accessibilityIdentifier("dosi.listen.notes")
            Toggle(isOn: Binding(get: { selected != nil && acknowledged == selected?.kind }, set: { knows in
                acknowledged = knows ? selected?.kind : nil
                if knows {
                    chosen = selected?.kind
                }
            })) { Text("Everyone who speaks knows that Dosi writes it down") }
                .toggleStyle(TickStyle())
                .disabled(selected == nil)
                .accessibilityIdentifier("dosi.listen.known")
            if let share = listener.downloading {
                ModelDownloadProgress(share: share, label: Text("Downloading the speech models (\(listener.downloadSize))"))
                    .accessibilityIdentifier("dosi.listen.downloading")
            } else if let error = listener.downloadError {
                HStack {
                    Text(verbatim: error.message).appTextStyle(.footnote).foregroundStyle(theme.colors.caution)
                    if error.retryable {
                        Button("Try again") { Task { await listener.prepare(retry: true) } }
                            .buttonStyle(.kodosi(.secondary, size: .small))
                    }
                }
            } else if listener.modelsReady == false {
                Text("The first start downloads the speech models (\(listener.downloadSize)).")
                    .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                Spacer()
                Button("Start") {
                    if let selected, acknowledged == selected.kind {
                        start(selected)
                    }
                }
                .buttonStyle(.kodosi(.primary, size: .small))
                .keyboardShortcut(.defaultAction)
                .disabled(selected == nil || acknowledged != selected?.kind || listener.downloadError?.retryable == false)
                .accessibilityIdentifier("dosi.listen.start")
            }
        }
        .padding(14).frame(width: 300)
        .onChange(of: selected?.kind) { acknowledged = nil }
        .task {
            while !Task.isCancelled {
                sources = deps.listener.driver.apps()
                try? await Task.sleep(for: .seconds(2))
            }
        }
        .task(id: listener.language) { await listener.prepare() }
    }

    private func row(_ source: CallListenSource, selected: Bool) -> some View {
        Button { chosen = source.kind } label: {
            HStack(spacing: 9) {
                Group {
                    if let bundle = source.bundle {
                        Image(nsImage: NSWorkspace.shared.icon(forFile: bundle.path)).resizable()
                    } else {
                        Image(icon: source.kind == .room ? .mic : .speaker).font(scaled: 12, weight: .semibold)
                            .foregroundStyle(theme.colors.inkMuted)
                    }
                }
                .frame(width: 18, height: 18)
                Text(Self.name(of: source)).appTextStyle(.body).foregroundStyle(theme.colors.ink).lineLimit(1)
                if source.playing {
                    Image(icon: .listen).font(scaled: 10, weight: .semibold).foregroundStyle(theme.colors.accentStrong)
                        .accessibilityLabel(Text("Plays sound"))
                }
                Spacer(minLength: 8)
                if selected {
                    Image(icon: .check).font(scaled: 11, weight: .bold).foregroundStyle(theme.colors.accentStrong)
                }
            }
            .padding(.horizontal, 10).frame(minHeight: 32)
            .contentShape(Rectangle())
            .background {
                RoundedRectangle(cornerRadius: Radius.sm, style: .continuous)
                    .fill(selected ? theme.colors.accent.opacity(0.12) : .clear)
            }
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("dosi.listen.source.\(Self.token(of: source))")
    }

    private static func name(of source: CallListenSource) -> String {
        switch source.kind {
        case .everything: String(localized: "All sound of this Mac")
        case .room: String(localized: "People in this room")
        case .app: source.name
        }
    }

    private static func token(of source: CallListenSource) -> String {
        switch source.kind {
        case .everything: "everything"
        case .room: "room"
        case .app: AccessibilityIdentifier.token(source.name)
        }
    }
}

private struct ModelDownloadProgress: View {
    @Environment(\.theme) private var theme
    let share: Double
    let label: Text

    var body: some View {
        HStack(spacing: 7) {
            if share > 0 {
                ProgressRing(value: share, size: 14, lineWidth: 2)
            } else {
                Spinner(size: 14)
            }
            label.fixedSize(horizontal: false, vertical: true)
            Text(share, format: .percent.precision(.fractionLength(0))).monospacedDigit().fixedSize()
        }
        .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
        .accessibilityElement(children: .combine)
    }
}

struct DosiListeningBar: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme

    var body: some View {
        let listener = deps.listener
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                switch listener.phase {
                case let .preparing(share):
                    if share < 1 {
                        ModelDownloadProgress(share: share, label: Text("Downloading the speech models"))
                    } else {
                        Spinner(size: 14)
                        Text("Starting").appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                    }
                case .listening, .stopping:
                    if listener.phase == .listening {
                        BreathingDot(color: theme.colors.danger, size: 7)
                    } else {
                        Circle().fill(theme.colors.danger).frame(width: 7, height: 7)
                    }
                    Text(listener.source.map(Self.listening(to:)) ?? "")
                        .appTextStyle(.footnote).fontWeight(.medium).foregroundStyle(theme.colors.ink).lineLimit(1)
                    if let since = listener.since, listener.phase == .listening {
                        Text(since, style: .timer).appTextStyle(.footnote).monospacedDigit().foregroundStyle(theme.colors.inkMuted)
                    }
                    Spacer(minLength: 4)
                    if listener.source?.kind == .room {
                        LevelBar(level: listener.levels[.others] ?? 0).tip("The room").accessibilityLabel(Text("The room"))
                    } else {
                        LevelBar(level: listener.levels[.you] ?? 0).tip("You").accessibilityLabel(Text("You"))
                        LevelBar(level: listener.levels[.others] ?? 0).tip("The call").accessibilityLabel(Text("The call"))
                    }
                case .off:
                    EmptyView()
                }
                Spacer(minLength: 0)
                Button(listener.phase == .stopping ? "Stopping" : "Stop") { listener.stop() }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .disabled(listener.phase == .stopping)
                    .accessibilityIdentifier("dosi.listen.stop")
            }
            if listener.silent, let source = listener.source {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Text(source.kind == .everything
                        ? String(localized: "Kodosi hears no sound yet. If people speak, allow Kodosi under System Audio Recording Only.")
                        : String(localized: "Kodosi hears no sound from \(source.name) yet. If people speak, allow Kodosi under System Audio Recording Only."))
                        .appTextStyle(.footnote).foregroundStyle(theme.colors.caution).fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 0)
                    Button("Open System Settings") { Privacy.open(.screenRecording) }
                        .buttonStyle(.kodosi(.tinted, size: .small))
                        .accessibilityIdentifier("dosi.listen.settings")
                }
            }
        }
        .padding(.horizontal, 12).padding(.vertical, 8)
        .background { BezelBackground(shape: RoundedRectangle(cornerRadius: 14, style: .continuous), fill: theme.colors.raised, bezel: .quiet) }
        .padding(.horizontal, 10)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("dosi.listening")
    }

    private static func listening(to source: CallListenSource) -> String {
        switch source.kind {
        case .everything: String(localized: "Listening to this Mac")
        case .room: String(localized: "Listening to this room")
        case .app: String(localized: "Listening to \(source.name)")
        }
    }
}

private struct LevelBar: View {
    @Environment(\.theme) private var theme
    let level: Double

    var body: some View {
        let clamped = min(max(level, 0), 1)
        Capsule().fill(theme.colors.ink.opacity(0.12))
            .frame(width: 26, height: 4)
            .overlay(alignment: .leading) {
                Capsule().fill(theme.colors.ready)
                    .frame(width: 26, height: 4)
                    .scaleEffect(x: clamped, y: 1, anchor: .leading)
            }
            .clipShape(Capsule())
            .animation(theme.motion.reduced ? nil : .linear(duration: 0.1), value: clamped)
    }
}
