import AppKit
import KodosiBridge
import KodosiDesign
import SwiftUI

struct CanvasPlace: Equatable {
    var open: String?
    var show: @MainActor (RuntimeSession, CanvasSection?) -> Void = { _, _ in }
    var hide: @MainActor () -> Void = {}

    static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.open == rhs.open
    }
}

extension EnvironmentValues {
    @Entry var canvasPlace = CanvasPlace()
}

struct CanvasPair {
    static let narrowest: CGFloat = 380

    let panel: CGFloat
    let narrow: Bool

    init(width: CGFloat, chosen: CGFloat?) {
        narrow = width < Self.narrowest * 2
        let most = max(Self.narrowest, width - Self.narrowest)
        panel = min(max(chosen ?? width / 2, Self.narrowest), most)
    }

    static func zoom(tile: CGSize, stage: CGSize) -> CGFloat {
        guard tile.width > 0, tile.height > 0 else { return 1 }
        return min(0.45, 320 / tile.width, stage.width * 0.28 / tile.width, stage.height * 0.4 / tile.height)
    }
}

struct CanvasStage<Terminal: View>: View {
    static var corner: CGFloat {
        16
    }

    @Environment(\.theme) private var theme
    @Environment(\.tileRadius) private var radius
    let canvas: RuntimeSession?
    let look: TerminalLook
    @Binding var wide: Bool
    @Binding var width: CGFloat?
    var tab: CGRect?
    var always = false
    var chat = false
    var isFocused = false
    var projectEmbedded = false
    let hide: () -> Void
    let terminal: Terminal

    init(canvas: RuntimeSession?, look: TerminalLook, wide: Binding<Bool>, width: Binding<CGFloat?>,
         tab: CGRect? = nil, always: Bool = false, chat: Bool = false, isFocused: Bool = false, projectEmbedded: Bool = false,
         hide: @escaping () -> Void, @ContentBuilder terminal: () -> Terminal)
    {
        self.canvas = canvas
        self.look = look
        _wide = wide
        _width = width
        self.tab = tab
        self.always = always
        self.chat = chat
        self.isFocused = isFocused
        self.projectEmbedded = projectEmbedded
        self.hide = hide
        self.terminal = terminal()
    }

    var body: some View {
        GeometryReader { geometry in
            let size = geometry.size
            let pair = CanvasPair(width: size.width, chosen: width)
            let open = canvas != nil
            let beside = open && !pair.narrow
            let zoomed = open && (wide || pair.narrow)
            let tile = CGSize(width: beside ? size.width - pair.panel : size.width, height: size.height)
            let zoom = CanvasPair.zoom(tile: tile, stage: size)
            let seam = size.width - pair.panel
            let targetDepth: CGFloat = beside && !zoomed ? CanvasBody.waist : 0
            ZStack(alignment: .trailing) {
                if open || always {
                    CanvasBody(look: look, seam: seam, depth: targetDepth, radius: radius, tab: tab,
                               chatEnd: chat && !zoomed ? (beside ? seam : size.width) : nil)
                        .animation(theme.motion.snappy, value: targetDepth)
                }
                terminal
                    .environment(\.terminalJoined, open || always)
                    .transformEnvironment(\.terminalInteractionEnabled) { $0 = $0 && !zoomed }
                    .modifier(ZoomedOut(away: zoomed, look: look, zoom: zoom, radius: radius,
                                        offset: CGSize(width: size.width - Self.corner - tile.width, height: -Self.corner),
                                        name: canvas?.name ?? "", chat: chat, narrow: pair.narrow,
                                        grow: pair.narrow ? hide : { wide = false }))
                    .padding(.trailing, beside ? pair.panel : 0)
                    .transaction(value: open) { $0.animation = nil }
                    .transaction(value: wide) { $0.animation = nil }
                    .zIndex(open ? 2 : 0)
                if let canvas {
                    CanvasPanel(session: canvas, look: look, wide: zoomed, isFocused: isFocused, projectEmbedded: projectEmbedded,
                                widen: pair.narrow ? nil : { wide = $0 }, hide: hide)
                        .frame(width: zoomed ? nil : pair.panel)
                        .id(canvas.id)
                        .zIndex(1)
                }
                if beside, !zoomed {
                    CanvasHandle(look: look, width: $width, current: pair.panel,
                                 widest: max(CanvasPair.narrowest, size.width - CanvasPair.narrowest))
                    {
                        wide = true
                    }
                    .padding(.trailing, pair.panel - CanvasHandle.reach / 2)
                    .zIndex(3)
                }
            }
        }
        .onChange(of: wide) { _, wide in
            if wide {
                NSApp.keyWindow?.makeFirstResponder(nil)
            }
        }
    }
}

struct CanvasPanel: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.canvasPlace) private var place
    @Environment(\.tileRadius) private var radius
    let session: RuntimeSession
    let look: TerminalLook
    let wide: Bool
    var isFocused = false
    var projectEmbedded = false
    let widen: ((Bool) -> Void)?
    let hide: () -> Void
    @State private var frames = CanvasFrames()
    @State private var hover = TileHover()
    @State private var adding = false
    @State private var revealed = false

    var body: some View {
        let current = deps.canvas.current(session)
        let shelf = current?.section == .files && deps.canvas.showsShelf(session.id)
        let shown = revealed || theme.motion.reduced
        VStack(spacing: 0) {
            header(shown: shown)
            VStack(spacing: 0) {
                if current?.section == .files {
                    CanvasFilesBar(session: session, store: deps.canvas, chosen: current?.key) { key in
                        deps.canvas.pick(key, in: session.id)
                    } remove: { item in
                        remove([item.key])
                    } actions: { item in
                        actions(item)
                    }
                    Rectangle().fill(theme.colors.hairline.opacity(0.6)).frame(height: 0.5)
                }
                ZStack {
                    if deps.canvas.watchingWindow(session) {
                        let control = deps.canvas.desktop(session)
                        DesktopWatch(DesktopTools(session, store: deps.canvas), close: hide)
                            .onDisappear { control.hide() }
                            .id(session.id)
                    } else if shelf {
                        CanvasShelf(session: session, store: deps.canvas) { key in
                            deps.canvas.pick(key, in: session.id)
                        } remove: { item in
                            remove([item.key])
                        } actions: { item in
                            actions(item)
                        }
                    } else if let current {
                        CanvasItemView(session: session, shown: current, store: deps.canvas, frames: frames, pages: deps.documentPages,
                                       ask: ask(current))
                            .id(current.key)
                    } else if deps.canvas.isOpening(session.id) {
                        Spinner(size: 18)
                    } else if session.isDosi {
                        DosiCanvasEmpty(canvas: session)
                    } else {
                        emptySessionCanvas
                    }
                }
                .transaction(value: current?.key) { $0.animation = nil }
                .transaction(value: shelf) { $0.animation = nil }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .overlay(alignment: .top) { progress(current) }
                .dropDestination(for: URL.self) { urls, _ in
                    let files = urls.filter(\.isFileURL)
                    guard !files.isEmpty else { return false }
                    deps.add(files, to: session)
                    place.show(session, .files)
                    return true
                }
            }
            .background(CanvasContentGround())
            .clipShape(RoundedRectangle(cornerRadius: max(Radius.sm, radius - 5), style: .continuous))
            .chromeScope()
            .padding(.top, 3).padding([.horizontal, .bottom], 5)
            .opacity(shown ? 1 : 0)
            .offset(x: shown ? 0 : 8)
            .animation(theme.motion.snappy, value: revealed)
        }
        .terminalScope(look)
        .onAppear {
            revealed = true
        }
        .onHover { inside in withAnimation(theme.motion.hover) { hover.inside = inside } }
        .onChange(of: current, initial: true) { _, current in
            if let current {
                deps.canvas.saw(current, in: session.id)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("canvas.\(AccessibilityIdentifier.token(session.id))")
    }

    @ContentBuilder
    private func header(shown: Bool) -> some View {
        if session.isDosi {
            HStack(spacing: 8) {
                CanvasDock(session: session, store: deps.canvas, chosen: deps.canvas.current(session)?.section, identifier: "canvas.key") { section in
                    deps.canvas.show(section, in: session)
                } close: { section in
                    deps.canvas.close(section, in: session)
                    if !deps.canvas.showsSomething(session) {
                        hide()
                    }
                } open: { section in
                    switch section {
                    case .browser: deps.openBrowser(of: session)
                    case .screen: deps.openScreen(of: session)
                    case .files: deps.canvas.show(section, in: session)
                    }
                } add: {
                    if deps.addFile(to: session) {
                        place.show(session, .files)
                    }
                }
                if deps.dosi.canvases.count > 1 {
                    DosiCanvasComputer(canvas: session)
                }
                Color.clear.frame(minWidth: 6, maxWidth: .infinity).titleBarGap()
                DosiCanvasHideButton(hover: hover, hide: hide)
            }
            .padding(.leading, wide ? 7 : 7 + CanvasBody.clearance).padding(.trailing, 6).frame(height: CanvasBody.band)
        } else {
            HStack(spacing: 4) {
                HStack(spacing: 4) {
                    if session.canControl {
                        adder
                    }
                    if let widen {
                        IconButton(title: wide ? "Side by side" : "More room",
                                   symbol: wide ? .shrink : .expand,
                                   identifier: "canvas.wide", size: 26, active: wide)
                        {
                            widen(!wide)
                        }
                    }
                }
                .opacity(shown ? 1 : 0)
                .animation(theme.motion.snappy, value: revealed)
                Color.clear.frame(minWidth: 6, maxWidth: .infinity).titleBarGap()
                SessionTileTrailingControls(
                    session: session, isFocused: isFocused, projectEmbedded: projectEmbedded,
                    showsActions: true, isClosing: false,
                    find: deps.workbench.showsChat(session) && !session.showsChatProgress ? {
                        if wide {
                            if let widen {
                                widen(false)
                            } else {
                                hide()
                            }
                        }
                        deps.workbench.findRequest = session.id
                    } : nil,
                ) {
                    deps.workbench.closeRequest = session.id
                }
            }
            .padding(.leading, wide ? 7 : 7 + CanvasBody.clearance).padding(.trailing, 6).frame(height: CanvasBody.band)
        }
    }

    private var adder: some View {
        let closed = deps.canvas.closedSections(session)
        return IconButton(title: "Open", symbol: .add, identifier: "canvas.key.open", size: 26, open: adding) {
            adding.toggle()
        }
        .kodosiPopover(isPresented: $adding, arrowEdge: .bottom, alignment: .leading) {
            VStack(alignment: .leading, spacing: 1) {
                ForEach(closed) { section in
                    Button {
                        adding = false
                        switch section {
                        case .browser:
                            deps.openBrowser(of: session)
                            place.show(session, .browser)
                        case .screen:
                            deps.openScreen(of: session)
                            place.show(session, .screen)
                        case .files:
                            deps.canvas.show(section, in: session)
                        }
                    } label: {
                        MenuRow(title: section.title, symbol: section.symbol)
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("canvas.key.open.\(section.rawValue)")
                }
                Button {
                    adding = false
                    if deps.addFile(to: session) {
                        place.show(session, .files)
                    }
                } label: {
                    MenuRow(title: String(localized: "Add a File…"), symbol: CanvasSymbol.addFile)
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier("canvas.key.add")
            }
            .padding(6).frame(width: 184)
            .chromeScope()
        }
    }

    private var emptySessionCanvas: some View {
        SessionCanvasEmpty {
            if session.canControl {
                FlowLayout(spacing: 8) {
                    Button {
                        if deps.addFile(to: session) {
                            place.show(session, .files)
                        }
                    } label: {
                        Label("Add a File…", icon: CanvasSymbol.addFile)
                    }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    Button {
                        deps.openBrowser(of: session)
                        place.show(session, .browser)
                    } label: {
                        Label("Open Browser", icon: .browserA)
                    }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    if session.showsScreen == true {
                        Button {
                            deps.openScreen(of: session)
                            place.show(session, .screen)
                        } label: {
                            Label("Open Screen", icon: CanvasSymbol.screen)
                        }
                        .buttonStyle(.kodosi(.secondary, size: .small))
                    }
                }
            }
        }
    }

    @ContentBuilder
    private func actions(_ item: CanvasItem) -> some View {
        if !item.missing {
            Button("Save a Copy…", icon: .save) { save(item) }
            if session.kind == .local {
                Button("Show in Finder", icon: .folder) {
                    NSWorkspace.shared.activateFileViewerSelecting([URL(filePath: item.filePath)])
                }
            }
        }
        if session.asks {
            Button(session.askTitle, icon: .messageAgent) { ask(about: .item(item), words: nil) }
        }
        Divider()
        Button("Remove from Canvas", icon: .close) { remove([item.key]) }
        if (session.canvas?.files.count ?? 0) > 1 {
            Button("Remove All from Canvas", icon: .close) {
                perform { try await deps.canvas.removeAll(in: session.id) }
            }
        }
        if !item.missing {
            Divider()
            Button("Move to Trash", icon: .trash) {
                perform { try await deps.canvas.trash(item, in: session.id) }
            }
        }
    }

    @ContentBuilder
    private func progress(_ current: CanvasShown?) -> some View {
        if let current, let part = deps.canvas.read(current.key, in: session.id) {
            GeometryReader { geometry in
                Capsule().fill(theme.colors.accent)
                    .frame(width: max(6, geometry.size.width * part), height: 2)
                    .animation(theme.motion.snappy, value: part)
            }
            .frame(height: 2)
            .transition(.opacity)
            .accessibilityHidden(true)
        }
    }

    private func ask(_ current: CanvasShown?) -> CanvasAsk? {
        guard let current, session.asks else { return nil }
        return CanvasAsk(title: session.askTitle, agent: session.asked) { words in
            ask(about: current, words: words)
        }
    }

    private func ask(about shown: CanvasShown, words: String?) {
        Task {
            let words: String? = if let words {
                words
            } else if case let .item(item) = shown {
                await selectedWords(of: item)
            } else {
                nil
            }
            let question = CanvasQuestion.about(shown, words: words)
            if session.isDosi {
                deps.askDosi(about: question)
                return
            }
            do {
                if deps.workbench.showsChat(session), session.face != nil {
                    deps.canvas.chat(session.id).write(question)
                } else {
                    try await deps.mutateSession("session.input", session: session, fields: ["text": .string(question)])
                }
                if let widen {
                    widen(false)
                } else {
                    hide()
                }
                deps.workbench.selectSession(session.id)
            } catch { deps.errorMessage = error.localizedDescription }
        }
    }

    private func selectedWords(of item: CanvasItem) async -> String? {
        if let words = await frames.selectedWords(of: item.key) {
            return words
        }
        return await deps.documentPages.selectedWords(of: item.key, in: session.id)
    }

    private func remove(_ keys: [String]) {
        perform { try await deps.canvas.remove(keys, in: session.id) }
    }

    private func perform(_ work: @escaping () async throws -> Void) {
        Task {
            do {
                try await work()
            } catch { deps.errorMessage = error.localizedDescription }
        }
    }

    private func save(_ item: CanvasItem) {
        Task {
            do {
                let (_, data) = try await deps.canvas.content(of: item, in: session.id)
                let panel = NSSavePanel()
                panel.nameFieldStringValue = item.name
                guard panel.runModal() == .OK, let url = panel.url else { return }
                try data.write(to: url, options: .atomic)
            } catch { deps.errorMessage = error.localizedDescription }
        }
    }
}

extension AppDependencies {
    func openBrowser(of session: RuntimeSession) {
        Task {
            do {
                try await canvas.openBrowser(of: session)
            } catch { errorMessage = error.localizedDescription }
        }
    }

    func openScreen(of session: RuntimeSession) {
        Task {
            do {
                try await canvas.openScreen(of: session)
            } catch { errorMessage = error.localizedDescription }
        }
    }

    func addFile(to session: RuntimeSession) -> Bool {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        guard panel.runModal() == .OK else { return false }
        add(panel.urls, to: session)
        return true
    }

    func add(_ files: [URL], to session: RuntimeSession) {
        Task {
            do {
                for file in files {
                    try await canvas.attach(file, in: session.id)
                }
            } catch { errorMessage = error.localizedDescription }
        }
    }
}

private struct ZoomedOut: ViewModifier {
    @Environment(\.theme) private var theme
    let away: Bool
    let look: TerminalLook
    let zoom: CGFloat
    let radius: CGFloat
    let offset: CGSize
    let name: String
    let chat: Bool
    let narrow: Bool
    let grow: () -> Void
    @State private var hovered = false

    func body(content: Content) -> some View {
        let lift = hovered && away ? 1.035 : 1
        content
            .allowsHitTesting(!away)
            .accessibilityHidden(away)
            .background {
                if away {
                    CanvasBody(look: look, seam: .greatestFiniteMagnitude, depth: 0, radius: radius,
                               chatEnd: chat ? .greatestFiniteMagnitude : nil)
                }
            }
            .overlay {
                if away {
                    Button(action: grow) { Color.clear.contentShape(RoundedRectangle(cornerRadius: radius)) }
                        .buttonStyle(.plain)
                        .onHover { hovered = $0 }
                        .help(narrow ? Text("Hide canvas") : Text("Side by side"))
                        .accessibilityLabel(Text(name))
                        .accessibilityHint(narrow ? Text("Hide canvas") : Text("Shows the session beside its canvas"))
                        .accessibilityIdentifier("canvas.terminal")
                }
            }
            .scaleEffect((away ? zoom : 1) * lift, anchor: .bottomTrailing)
            .offset(away ? offset : .zero)
            .animation(theme.motion.hover, value: hovered)
    }
}

private struct CanvasContentGround: View {
    @Environment(\.theme) private var theme

    var body: some View {
        theme.colors.sheet
    }
}

struct CanvasHandle: View {
    static let reach: CGFloat = 12

    @Environment(\.theme) private var theme
    let look: TerminalLook
    @Binding var width: CGFloat?
    let current: CGFloat
    let widest: CGFloat
    let widen: () -> Void
    @State private var start: CGFloat?
    @State private var hovered = false

    var body: some View {
        Capsule().fill(AppTheme(look: look).colors.inkFaint.opacity(hovered || start != nil ? 0.7 : 0))
            .frame(width: 3, height: 34)
            .frame(width: Self.reach).frame(maxHeight: .infinity)
            .padding(.top, CanvasBody.band)
            .contentShape(Rectangle())
            .pointerStyle(.columnResize)
            .onHover { hovered = $0 }
            .animation(theme.motion.hover, value: hovered)
            .gesture(DragGesture(minimumDistance: 1, coordinateSpace: .global).onChanged { value in
                let from = start ?? current
                start = from
                width = min(max(from - value.translation.width, CanvasPair.narrowest), widest)
            }.onEnded { _ in start = nil })
            .onTapGesture(count: 2, perform: widen)
            .accessibilityHidden(true)
    }
}

private struct DosiCanvasHideButton: View {
    let hover: TileHover
    let hide: () -> Void

    var body: some View {
        IconButton(title: "Hide canvas", symbol: .canvas, identifier: "canvas.hide", size: 26, action: hide)
            .opacity(hover.inside ? 1 : 0.28)
    }
}
