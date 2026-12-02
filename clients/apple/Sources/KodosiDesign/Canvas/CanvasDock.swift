import KodosiBridge
import SwiftUI

public struct CanvasDock: View {
    @Environment(\.theme) private var theme
    @Namespace private var thumb
    let session: RuntimeSession
    let store: CanvasStore
    let chosen: CanvasSection?
    let flight: Namespace.ID?
    let identifier: String
    let press: (CanvasSection) -> Void
    let close: ((CanvasSection) -> Void)?
    let open: ((CanvasSection) -> Void)?
    let add: (() -> Void)?
    @State private var told: Told?
    @State private var tellings = 0
    @State private var pointed: CanvasSection?
    @State private var adding = false

    public init(session: RuntimeSession, store: CanvasStore, chosen: CanvasSection?, flight: Namespace.ID? = nil, identifier: String,
                press: @escaping (CanvasSection) -> Void, close: ((CanvasSection) -> Void)? = nil,
                open: ((CanvasSection) -> Void)? = nil, add: (() -> Void)? = nil)
    {
        self.session = session
        self.store = store
        self.chosen = chosen
        self.flight = flight
        self.identifier = identifier
        self.press = press
        self.close = close
        self.open = open
        self.add = add
    }

    private struct Told: Equatable {
        let section: CanvasSection
        let words: String
    }

    private struct Change: Equatable {
        let key: String
        let changed: UInt64
    }

    public var body: some View {
        let canvas = session.canvas
        let sections = close == nil ? canvas?.sections ?? [] : store.sections(session)
        let closed = open == nil ? [] : store.closedSections(session)
        HStack(spacing: 4) {
            HStack(spacing: 2) {
                ForEach(sections) { section in
                    key(section, canvas: canvas)
                        .transition(.scale(scale: 0.7).combined(with: .opacity))
                }
            }
            // Drawn in the container background so the sliding highlight stays behind every key:
            // the iPhone lifts the chosen key over the key that it slides from.
            .background {
                if let chosen, sections.contains(chosen) {
                    RaisedBackground(shape: Capsule(), fill: theme.colors.raised, elevation: .resting)
                        .matchedGeometryEffect(id: chosen, in: thumb, isSource: false)
                }
            }
            .padding(2)
            .wellCapsule()
            .fixedSize()
            .modifier(Flight(id: session.id, space: flight))
            if let open, !closed.isEmpty || add != nil {
                adder(closed, open: open)
                    .transition(.opacity)
            }
        }
        .animation(theme.motion.snappy, value: sections)
        .animation(theme.motion.snappy, value: told)
        .animation(theme.motion.snappy, value: chosen)
        .animation(theme.motion.snappy, value: pointed)
        .onChange(of: sections) { _, sections in
            if let pointed, !sections.contains(pointed) {
                self.pointed = nil
            }
        }
        .onChange(of: canvas?.items.max { $0.changed < $1.changed }.map { Change(key: $0.key, changed: $0.changed) }) { _, change in
            if let change, let item = canvas?.items.first(where: { $0.key == change.key }) {
                tell(Told(section: .files, words: item.name))
            }
        }
        .onAppear {
            if let newest = canvas?.items.max(by: { $0.changed < $1.changed }), store.isNew(.item(newest), in: session.id) {
                tell(Told(section: .files, words: newest.name))
            }
        }
        .onChange(of: canvas?.change) { _, change in
            if change?.key == CanvasShown.browserKey {
                tell(Told(section: .browser, words: CanvasSection.browser.title))
            }
        }
        .task(id: tellings) {
            guard tellings > 0 else { return }
            try? await Task.sleep(for: .seconds(4))
            guard !Task.isCancelled else { return }
            told = nil
        }
    }

    private func tell(_ news: Told) {
        told = news
        tellings += 1
    }

    /// Always shows the close button on the selected key so its width never follows the pointer;
    /// otherwise the key left after a close flickered under a stationary pointer.
    private func key(_ section: CanvasSection, canvas: KodosiBridge.Canvas?) -> some View {
        let selected = section == chosen
        let closing = close != nil && (selected || pointed == section)
        let words: String? = selected || closing ? section.title : told?.section == section ? told?.words : nil
        let count = section == .files ? canvas?.items.count ?? 0 : 0
        let news = !selected && (canvas?.shown.contains { $0.section == section && store.isNew($0, in: session.id) } ?? false)
        let newest = section == .files ? canvas?.items.map(\.changed).max() : nil
        let doing = section == .browser && canvas?.browser?.doing != nil
        return Button { press(section) } label: {
            HStack(spacing: 5) {
                Image(icon: selected ? section.symbol.fill : section.symbol)
                    .font(scaled: 11.5, weight: .semibold)
                    .foregroundStyle(selected ? theme.colors.accentStrong : theme.colors.inkMuted)
                if let words {
                    Text(words).lineLimit(1).truncationMode(.middle)
                        .frame(maxWidth: 160, alignment: .leading)
                        .fixedSize(horizontal: true, vertical: false)
                        .foregroundStyle(selected ? theme.colors.ink : theme.colors.inkMuted)
                        .transition(.opacity.combined(with: .offset(x: -6)))
                } else if count > 1 {
                    Text(count, format: .number).monospacedDigit()
                        .appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                }
            }
            .appTextStyle(.footnote).fontWeight(.medium)
            .padding(.leading, words == nil ? 7 : 9).padding(.trailing, (words == nil ? 7 : 11) + (closing ? 16 : 0))
            .frame(minWidth: 26).controlHeight(24)
            // Clip the label inside the shrinking pill as it fades out, before adding the unread
            // dot overlay whose pulse ring extends outside the bounds.
            .clipped()
            .background { Color.clear.matchedGeometryEffect(id: section, in: thumb) }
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
        .help(section.title)
        .accessibilityLabel(Text(section.title))
        .accessibilityValue(count > 0 ? Text(count, format: .number) : Text(verbatim: ""))
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("\(identifier).\(section.rawValue)")
        .accessibilityActions {
            if let close {
                Button { close(section) } label: { Text("Close", bundle: .module) }
            }
        }
        .modifier(CloseMenu(close: close.map { close in { close(section) } }))
        // Clips the fading close button inside the pill without shrinking its touch target.
        .overlay {
            ZStack(alignment: .trailing) {
                if closing, let close {
                    RemoveKey(size: 14, title: String(localized: "Close", bundle: .module),
                              identifier: "\(identifier).close.\(section.rawValue)") { close(section) }
                        .padding(.trailing, 5)
                        .transition(.opacity)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .trailing)
            .clipped()
        }
        .onHover { inside in
            if inside {
                pointed = section
            } else if pointed == section {
                pointed = nil
            }
        }
        #if os(iOS)
        // Raise above the next key so its expanded touch target does not cover this close button.
        .zIndex(closing ? 1 : 0)
        #endif
    }

    @ContentBuilder
    private func adder(_ closed: [CanvasSection], open: @escaping (CanvasSection) -> Void) -> some View {
        let plus = Image(icon: .add).font(.system(size: 10.5, weight: .bold)).foregroundStyle(theme.colors.inkMuted)
            .frame(width: 24, height: 24).touchTarget(Circle())
        #if os(macOS)
            Button { adding.toggle() } label: { plus }
                .buttonStyle(PressScaleStyle(scale: 0.88))
                .help(String(localized: "Open", bundle: .module))
                .accessibilityLabel(Text("Open", bundle: .module))
                .accessibilityIdentifier("\(identifier).open")
                .kodosiPopover(isPresented: $adding, arrowEdge: .bottom, alignment: .leading) {
                    VStack(alignment: .leading, spacing: 1) {
                        ForEach(closed) { section in
                            Button {
                                adding = false
                                open(section)
                            } label: {
                                MenuRow(title: section.title, symbol: section.symbol)
                            }
                            .buttonStyle(.plain)
                            .accessibilityIdentifier("\(identifier).open.\(section.rawValue)")
                        }
                        if let add {
                            Button {
                                adding = false
                                add()
                            } label: {
                                MenuRow(title: String(localized: "Add a File…", bundle: .module), symbol: CanvasSymbol.addFile)
                            }
                            .buttonStyle(.plain)
                            .accessibilityIdentifier("\(identifier).add")
                        }
                    }
                    .padding(6).frame(width: 184)
                }
        #else
            Menu {
                ForEach(closed) { section in
                    Button(section.title, icon: section.symbol) { open(section) }
                }
                if let add {
                    Button(String(localized: "Add a File…", bundle: .module), icon: CanvasSymbol.addFile, action: add)
                        .accessibilityIdentifier("\(identifier).add")
                }
            } label: { plus }
                .accessibilityLabel(Text("Open", bundle: .module))
                .accessibilityIdentifier("\(identifier).open")
        #endif
    }
}

/// Adds a context-menu close action so touch devices without hover can close inactive sections.
private struct CloseMenu: ViewModifier {
    let close: (() -> Void)?

    func body(content: Content) -> some View {
        if let close {
            content.contextMenu {
                Button(action: close) {
                    Label { Text("Close", bundle: .module) } icon: { Image(icon: .close) }
                }
            }
        } else {
            content
        }
    }
}

private struct Flight: ViewModifier {
    let id: String
    let space: Namespace.ID?

    func body(content: Content) -> some View {
        if let space {
            content.matchedGeometryEffect(id: id, in: space)
        } else {
            content
        }
    }
}
