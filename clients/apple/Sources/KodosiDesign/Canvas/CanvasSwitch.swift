import KodosiBridge
import SwiftUI

/// What a canvas holds and the way to each section. Empty sections are fainter. Each kind carries its
/// word while there is room; where there is not, only the chosen one does.
public struct CanvasSwitch: View {
    let session: RuntimeSession
    let store: CanvasStore
    /// The kind the open canvas shows. Nil beside a closed canvas.
    let chosen: CanvasSection?
    /// The kinds carry their words, and the kinds with nothing yet are offered. Off for the short form
    /// beside a closed canvas, which lists only what the canvas holds.
    let named: Bool
    let identifier: String
    let press: (CanvasSection) -> Void

    public init(session: RuntimeSession, store: CanvasStore, chosen: CanvasSection?, named: Bool = false, identifier: String,
                press: @escaping (CanvasSection) -> Void)
    {
        self.session = session
        self.store = store
        self.chosen = chosen
        self.named = named
        self.identifier = identifier
        self.press = press
    }

    @State private var told: CanvasKeys.Told?

    private struct Change: Equatable {
        let key: String
        let changed: UInt64
    }

    private var kinds: [CanvasSection] {
        let held = session.canvas?.sections ?? []
        return CanvasSection.allCases.filter { kind in
            if held.contains(kind) { return true }
            switch kind {
            case .files: return named
            case .browser: return named && session.canControl
            case .screen: return named && session.showsScreen == true
            #if os(macOS)
                case .code: return named ? store.offersCode(session) : store.hasCode(session)
            #endif
            }
        }
    }

    public var body: some View {
        let kinds = kinds
        let canvas = session.canvas
        let newest = canvas?.items.max { $0.changed < $1.changed }
        if !kinds.isEmpty {
            Group {
                if named {
                    ViewThatFits(in: .horizontal) {
                        keys(kinds, wordy: true)
                        keys(kinds, wordy: false)
                    }
                } else {
                    keys(kinds, wordy: false)
                }
            }
            .onChange(of: newest.map { Change(key: $0.key, changed: $0.changed) }) { _, change in
                if change != nil, let newest {
                    tell(.files, newest.name)
                }
            }
            .onAppear {
                #if os(macOS)
                    if let target = canvas?.code, store.waitingForCode(session), !target.name.isEmpty {
                        tell(.code, target.name)
                        return
                    }
                #endif
                if let newest, store.isNew(.item(newest), in: session.id) {
                    tell(.files, newest.name)
                }
            }
            .onChange(of: canvas?.change) { _, change in
                if change?.key == CanvasShown.browserKey {
                    tell(.browser, CanvasSection.browser.title)
                }
            }
            #if os(macOS)
            .onChange(of: canvas?.code) { _, target in
                if let target, store.offersCode(session), !target.name.isEmpty { tell(.code, target.name) }
            }
            #endif
            .turns($told, to: nil, after: .seconds(4))
        }
    }

    private func keys(_ kinds: [CanvasSection], wordy: Bool) -> some View {
        let files = named && store.showsEmptyFiles(session.id) && !store.watchingWindow(session)
        let selected = files ? CanvasSection.files : chosen
        return CanvasKeys(session: session, store: store, kinds: kinds, chosen: selected, named: named, wordy: wordy,
                          told: told, identifier: identifier, press: press)
    }

    /// Says for a moment what came to a kind: the file's name, or that the browser moved.
    private func tell(_ section: CanvasSection, _ words: String) {
        told = CanvasKeys.Told(section: section, words: words)
    }
}

/// One drawing of the switch: every kind with its word, or only the chosen one.
private struct CanvasKeys: View {
    struct Told: Equatable {
        let section: CanvasSection
        let words: String
        let id = UUID()
    }

    @Environment(\.theme) private var theme
    @Namespace private var thumb
    let session: RuntimeSession
    let store: CanvasStore
    let kinds: [CanvasSection]
    let chosen: CanvasSection?
    let named: Bool
    let wordy: Bool
    let told: Told?
    let identifier: String
    let press: (CanvasSection) -> Void

    var body: some View {
        HStack(spacing: 2) {
            ForEach(kinds) { kind in
                key(kind).transition(.scale(scale: 0.7).combined(with: .opacity))
            }
        }
        .background {
            if let chosen, kinds.contains(chosen) {
                RaisedBackground(shape: Capsule(), fill: theme.colors.raised, elevation: .resting)
                    .matchedGeometryEffect(id: chosen, in: thumb, isSource: false)
            }
        }
        .padding(2)
        .wellCapsule()
        .fixedSize()
        .animation(theme.motion.snappy, value: kinds)
        .animation(theme.motion.snappy, value: told)
        .animation(theme.motion.snappy, value: chosen)
    }

    private func key(_ kind: CanvasSection) -> some View {
        let canvas = session.canvas
        let selected = kind == chosen
        #if os(macOS)
            let code = selected && kind == .code ? store.codeSession(session) : nil
            let waiting = code?.pending == true
            let there = kind == .code ? store.hasCode(session) : canvas?.sections.contains(kind) == true
            let newCode = kind == .code && (store.waitingForCode(session) || store.hasCodeDraft(in: session.id))
        #else
            let waiting = false
            let there = canvas?.sections.contains(kind) == true
            let newCode = false
        #endif
        let heard = (!selected || waiting) && told?.section == kind ? told?.words : nil
        let words = heard ?? (named && (wordy || selected) ? kind.title : nil)
        let count = kind == .files ? canvas?.items.count ?? 0 : 0
        let news = waiting || (!selected && (newCode || canvas?.shown.contains { $0.section == kind && store.isNew($0, in: session.id) } == true))
        let newest = kind == .files ? canvas?.items.map(\.changed).max() : nil
        let doing = kind == .browser && canvas?.browser?.doing != nil
        let title = there ? kind.title : kind.opening
        return Button {
            #if os(macOS)
                if selected { code?.accept() }
            #endif
            press(kind)
        } label: {
            HStack(spacing: 5) {
                Image(icon: selected ? kind.symbol.fill : kind.symbol)
                    .font(scaled: 11.5, weight: .semibold)
                    .foregroundStyle(selected ? theme.colors.accentStrong : theme.colors.inkMuted)
                if let words {
                    Text(words).lineLimit(1).truncationMode(.middle)
                        .frame(maxWidth: 160, alignment: .leading)
                        .fixedSize(horizontal: true, vertical: false)
                        .foregroundStyle(selected ? theme.colors.ink : theme.colors.inkMuted)
                        .transition(.opacity.combined(with: .offset(x: -6)))
                }
                if count > 1, heard == nil {
                    Text(count, format: .number).monospacedDigit()
                        .appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                }
            }
            .appTextStyle(.footnote).fontWeight(.medium)
            .padding(.leading, words == nil ? 7 : 9).padding(.trailing, words == nil ? 7 : 11)
            .frame(minWidth: 26).controlHeight(24)
            .background { Color.clear.matchedGeometryEffect(id: kind, in: thumb) }
            .wash(trigger: newest, radius: 12)
            .overlay {
                if doing {
                    LightRim(.working, cornerRadius: 12, lineWidth: 1.5).transition(.opacity)
                }
            }
            .overlay(alignment: .topTrailing) {
                if news {
                    BreathingDot(color: theme.colors.glowOrange, size: 6).offset(x: -1, y: 1)
                        .allowsHitTesting(false).transition(AnyTransition.pop)
                }
            }
            .touchTarget(Capsule())
        }
        .buttonStyle(.plain)
        .opacity(there || selected ? 1 : 0.5)
        .help(title)
        .accessibilityLabel(Text(title))
        .accessibilityValue(count > 0 ? Text(count, format: .number) : Text(verbatim: ""))
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("\(identifier).\(kind.rawValue)")
    }
}

private extension CanvasSection {
    /// What a press does to a kind the canvas does not hold yet.
    var opening: String {
        switch self {
        case .files: title
        case .browser: String(localized: "Open Browser", bundle: .module)
        case .screen: String(localized: "Open Screen", bundle: .module)
        #if os(macOS)
            case .code: title
        #endif
        }
    }
}
