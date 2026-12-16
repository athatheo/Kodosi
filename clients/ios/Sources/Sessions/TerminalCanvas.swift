import KodosiBridge
import KodosiDesign
import SwiftUI
import UniformTypeIdentifiers

struct CanvasKey: View {
    @Environment(\.theme) private var theme
    let session: RuntimeSession
    let canvas: CanvasStore
    let identifier: String
    let open: () -> Void

    var body: some View {
        let news = canvas.hasNews(session)
        Button(action: open) {
            Image(icon: .canvas)
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(theme.colors.inkMuted)
                .hop(when: news)
                .frame(width: 36, height: 28)
                .overlay(alignment: .topTrailing) {
                    if news {
                        BreathingDot(color: theme.colors.glowOrange, size: 6).offset(x: -3, y: 3).transition(AnyTransition.pop)
                    }
                }
                .wellCapsule()
                .touchTarget()
        }
        .buttonStyle(PressScaleStyle())
        .accessibilityLabel(Text("Canvas"))
        .accessibilityValue(news ? Text("Something new") : Text(verbatim: ""))
        .accessibilityIdentifier(identifier)
    }
}

struct CanvasBanner: View {
    static let stay = Duration.seconds(6)

    @Environment(\.theme) private var theme
    @ScaledMetric(relativeTo: .footnote) private var glyph: CGFloat = 12
    let news: CanvasNews
    let open: () -> Void
    let dismiss: () -> Void

    var body: some View {
        HStack(spacing: 10) {
            Image(icon: news.shown.symbol)
                .font(.system(size: glyph, weight: .semibold))
                .foregroundStyle(theme.colors.accentStrong)
            Text(news.shown.title)
                .appTextStyle(.footnote)
                .foregroundStyle(theme.colors.ink)
                .lineLimit(1)
                .truncationMode(.middle)
            Button("Open", action: open)
                .buttonStyle(.kodosi(.tinted, size: .small))
                .accessibilityIdentifier("terminal.canvasBanner.open")
            IconButton(title: "Close", symbol: .close, identifier: "terminal.canvasBanner.close", size: 28, action: dismiss)
        }
        .padding(.leading, 14)
        .padding(.trailing, 6)
        .padding(.vertical, 6)
        .raisedCapsule(fill: theme.colors.lifted, elevation: .floating)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("terminal.canvasBanner")
    }
}

private struct CanvasCopy {
    let name: String
    let data: Data
}

struct CanvasFilePicker: ViewModifier {
    @Environment(AppModel.self) private var model
    @Binding var isPresented: Bool
    let session: RuntimeSession?
    let added: () -> Void

    func body(content: Content) -> some View {
        content.fileImporter(isPresented: $isPresented, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
            guard let session, case let .success(files) = result else { return }
            Task {
                do {
                    for file in files {
                        try await model.sessions.canvas.attach(file, in: session.id)
                    }
                    added()
                } catch { model.notices.show(error) }
            }
        }
    }
}

struct CanvasScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.theme) private var theme
    let sessionId: String
    @State private var frames = CanvasFrames()
    @State private var typing = false
    @State private var addingFile = false
    @State private var copy: CanvasCopy?

    private var store: CanvasStore {
        model.sessions.canvas
    }

    var body: some View {
        let session = model.canvasSession(sessionId)
        let current = session.flatMap(store.current)
        let shelf = current?.section == .files && store.showsShelf(sessionId)
        let shows = session.map(store.showsSomething) == true || store.isOpening(sessionId)
        NavigationStack {
            VStack(spacing: 0) {
                if let session, current?.section == .files {
                    CanvasFilesBar(session: session, store: store, chosen: current?.key) { key in
                        store.pick(key, in: session.id)
                    } remove: { item in
                        remove([item.key], from: session)
                    } actions: { item in
                        actions(item, in: session)
                    }
                    Rectangle().fill(theme.colors.hairline.opacity(0.6)).frame(height: 0.5)
                }
                ZStack {
                    if let session, store.watchingWindow(session), !model.lock.locked {
                        DesktopWatch(DesktopTools(session, store: store)) { dismiss() }
                    } else if let session, shelf {
                        CanvasShelf(session: session, store: store) { key in
                            store.pick(key, in: session.id)
                        } remove: { item in
                            remove([item.key], from: session)
                        } actions: { item in
                            actions(item, in: session)
                        }
                    } else if let session, let current {
                        CanvasItemView(session: session, shown: current, store: store, frames: frames, pages: model.sessions.documentPages,
                                       typing: typing && !model.lock.locked, ask: ask(current, in: session))
                            .id(current.key)
                    } else if store.isOpening(sessionId) {
                        Spinner(size: 22)
                    } else if let session, session.isDosi {
                        DosiCanvasEmpty(canvas: session)
                    } else if session?.canvas == nil {
                        EmptyState(title: "The canvas shows nothing.") {
                            IconTile(symbol: .canvas, tint: TileTint.graphite, size: 52)
                        } actions: {
                            EmptyView()
                        }
                    }
                }
                .transaction(value: current?.key) { $0.animation = nil }
                .transaction(value: shelf) { $0.animation = nil }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            .background(theme.colors.sheet)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    IconButton(title: "Done", symbol: .close, identifier: "canvas.done", size: 32) {
                        store.closeCanvas(sessionId)
                        dismiss()
                    }
                }
                .sharedBackgroundVisibility(.hidden)
                if let session, session.canvas != nil {
                    ToolbarItem(placement: .principal) {
                        CanvasDock(session: session, store: store, chosen: current?.section, identifier: "canvas.key") { section in
                            store.show(section, in: session)
                        } close: { section in
                            store.close(section, in: session)
                        } open: { section in
                            switch section {
                            case .browser: openBrowser(of: session)
                            case .screen: openScreen(of: session)
                            case .files: store.show(section, in: session)
                            }
                        } add: {
                            addingFile = true
                        }
                        .frame(minHeight: 44)
                    }
                    .sharedBackgroundVisibility(.hidden)
                }
                if let session, let current, session.canControl, current.section != .files {
                    ToolbarItem(placement: .primaryAction) {
                        IconButton(title: "Keyboard", symbol: typing ? .hideKeyboard : .keyboard,
                                   identifier: "canvas.keyboard", size: 32, active: typing) { typing.toggle() }
                            .disabled(current.section == .screen && !store.screenFeed(session.id).canControl)
                    }
                    .sharedBackgroundVisibility(.hidden)
                }
            }
        }
        .modifier(CanvasFilePicker(isPresented: $addingFile, session: session) {})
        .fileExporter(isPresented: Binding { copy != nil } set: { _ in copy = nil }, item: copy?.data, contentTypes: [.data],
                      defaultFilename: copy?.name) { _ in copy = nil }
        .onChange(of: current, initial: true) { _, current in
            if let current {
                store.saw(current, in: sessionId)
            }
        }
        .onChange(of: shows) { _, shows in
            if !shows {
                dismiss()
            }
        }
        .onChange(of: model.lock.locked) { _, locked in
            if locked, let session, store.watchingWindow(session) {
                store.closeCanvas(sessionId)
                dismiss()
            }
        }
    }

    @ContentBuilder
    private func actions(_ item: CanvasItem, in session: RuntimeSession) -> some View {
        if !item.missing {
            Button("Save a Copy…", icon: .save) { save(item, from: session) }
        }
        if session.asks {
            Button(session.askTitle, icon: .messageAgent) { ask(about: .item(item), words: nil, in: session) }
        }
        Divider()
        Button("Remove from Canvas", icon: .close, role: .destructive) { remove([item.key], from: session) }
        if (session.canvas?.files.count ?? 0) > 1 {
            Button("Remove All from Canvas", icon: .close, role: .destructive) {
                perform { try await store.removeAll(in: session.id) }
            }
        }
        if !item.missing {
            Divider()
            Button("Move to Trash", icon: .trash, role: .destructive) {
                perform { try await store.trash(item, in: session.id) }
            }
        }
    }

    private func ask(_ current: CanvasShown, in session: RuntimeSession) -> CanvasAsk? {
        guard session.asks else { return nil }
        return CanvasAsk(title: session.askTitle, agent: session.asked) { words in
            ask(about: current, words: words, in: session)
        }
    }

    private func ask(about shown: CanvasShown, words: String?, in session: RuntimeSession) {
        Task {
            let words: String? = if let words {
                words
            } else if case let .item(item) = shown {
                await selectedWords(of: item, in: session)
            } else {
                nil
            }
            let question = CanvasQuestion.about(shown, words: words)
            if session.isDosi {
                model.dosi.ask(about: question)
                dismiss()
                return
            }
            do {
                if session.shownFace == .chat, session.face != nil {
                    store.chat(session.id).write(question)
                } else {
                    try await model.sessions.mutate("session.input", session: session, fields: ["text": .string(question)])
                }
                dismiss()
            } catch { model.notices.show(error) }
        }
    }

    private func selectedWords(of item: CanvasItem, in session: RuntimeSession) async -> String? {
        if let words = await frames.selectedWords(of: item.key) {
            return words
        }
        return await model.sessions.documentPages.selectedWords(of: item.key, in: session.id)
    }

    private func save(_ item: CanvasItem, from session: RuntimeSession) {
        Task {
            do {
                let (_, data) = try await store.content(of: item, in: session.id)
                copy = CanvasCopy(name: item.name, data: data)
            } catch { model.notices.show(error) }
        }
    }

    private func openBrowser(of session: RuntimeSession) {
        Task {
            do {
                try await store.openBrowser(of: session)
            } catch { model.notices.show(error) }
        }
    }

    private func openScreen(of session: RuntimeSession) {
        Task {
            do {
                try await store.openScreen(of: session)
            } catch { model.notices.show(error) }
        }
    }

    private func remove(_ keys: [String], from session: RuntimeSession) {
        perform { try await store.remove(keys, in: session.id) }
    }

    private func perform(_ work: @escaping () async throws -> Void) {
        Task {
            do {
                try await work()
            } catch { model.notices.show(error) }
        }
    }
}
