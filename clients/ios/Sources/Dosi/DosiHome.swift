import KodosiBridge
import KodosiDesign
import SwiftUI

struct DosiHome: View {
    @Environment(AppModel.self) private var model
    @Environment(\.openRoute) private var openRoute
    @Environment(\.openURL) private var openURL
    let showTab: (MainTab) -> Void
    @State private var openCanvas: String?

    var body: some View {
        DosiScreen(openCanvas: $openCanvas)
            .environment(place)
            .navigationDestination(for: SessionRoute.self) { SessionScreen(sessionId: $0.sessionId) }
            .navigationDestination(for: ProjectRoute.self) { ProjectScreen(projectId: $0.projectId) }
    }

    private var place: DosiPlace {
        let model = model
        return DosiPlace(
            dosi: model.dosi,
            terminal: { referred($0, in: model.sessions.entries, id: \.id, name: \.name) },
            project: { referred($0, in: model.projects.entries, id: \.id, name: \.name) },
            sessions: { model.sessions.entries.filter { !$0.hidden } },
            projects: { model.projects.entries },
            open: open,
            show: show,
            send: { model.sendToDosi($0) },
            canSend: { model.dosiConnected && model.dosiComputer != nil },
        )
    }

    private func show(_ tool: DosiTool, on computer: String?) {
        guard let canvas = model.dosi.canvas(showing: tool, on: computer) else { return }
        if let shown = canvas.canvas?.shown(by: tool, in: canvas.workingDir) {
            model.sessions.canvas.open(shown, in: canvas)
        } else {
            model.sessions.canvas.open(canvas)
        }
        openCanvas = canvas.id
    }

    private func open(_ target: DosiTarget) {
        switch target.kind {
        case .terminal:
            if let session = referred(target.value, in: model.sessions.entries, id: \.id, name: \.name) {
                openRoute(SessionRoute(sessionId: session.id))
            }
        case .project:
            if let project = referred(target.value, in: model.projects.entries, id: \.id, name: \.name) {
                openRoute(ProjectRoute(projectId: project.id))
            }
        case .terminals:
            showTab(.sessions)
        case .projects:
            showTab(.projects)
        case .url:
            if let url = URL(string: target.value), ["http", "https"].contains(url.scheme?.lowercased() ?? "") {
                openURL(url)
            }
        case .agent, .file, .query, .command, .tool:
            break
        }
    }
}

private struct DosiScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
    @FocusState private var composing: Bool
    @Binding var openCanvas: String?
    @State private var shown = false
    @State private var finding = false
    @State private var width: CGFloat = 0
    @State private var viewing: String?
    @State private var arrival: CanvasNews?

    var body: some View {
        let canvas = model.dosiCanvas
        DosiThread(listening: composing || model.dosiTalk.shown?.phase == .listening, finding: $finding)
            .contentMargins(.horizontal, max(0, (width - 760) / 2), for: .scrollContent)
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
            .scrollDismissesKeyboard(.interactively)
            .safeAreaBar(edge: .bottom) { DosiComposer(focused: $composing) }
            .background(theme.colors.ground)
            .tabPage("Dosi", inline: true)
            .toolbar {
                if let canvas, canvas.canvas != nil {
                    ToolbarItem(placement: .topBarTrailing) {
                        CanvasKey(session: canvas, canvas: model.sessions.canvas, identifier: "dosi.canvas") {
                            model.sessions.canvas.open(canvas)
                            openCanvas = canvas.id
                        }
                    }
                    .sharedBackgroundVisibility(.hidden)
                }
                if !model.dosi.items.isEmpty {
                    ToolbarItem(placement: .primaryAction) { DosiNewChat() }
                        .sharedBackgroundVisibility(.hidden)
                    ToolbarItem(placement: .topBarTrailing) {
                        Menu {
                            Button("Find in chat", icon: .search) { finding.toggle() }
                                .accessibilityIdentifier("dosi.find")
                        } label: {
                            ActionsKey(lit: false).touchTarget()
                        }
                        .accessibilityLabel(Text("More"))
                    }
                    .sharedBackgroundVisibility(.hidden)
                }
            }
            .overlay(alignment: .top) {
                if let arrival, let canvas, canvas.canvas?.shown(arrival.shown.key) != nil {
                    CanvasBanner(news: arrival) {
                        model.sessions.canvas.open(arrival.shown, in: canvas)
                        openCanvas = canvas.id
                    } dismiss: {
                        model.sessions.canvas.closeCanvas(canvas.id)
                        self.arrival = nil
                    }
                    .padding(8)
                    .transition(.move(edge: .top).combined(with: .opacity))
                }
            }
            .animation(theme.motion.spring, value: arrival)
            .fullScreenCover(isPresented: Binding { openCanvas != nil } set: { open in
                if !open {
                    openCanvas = nil
                }
            }) {
                if let openCanvas {
                    CanvasScreen(sessionId: openCanvas)
                }
            }
            .onAppear {
                shown = true
                see()
                view(canvas, while: true)
                follow(canvas)
            }
            .onDisappear {
                shown = false
                view(canvas, while: false)
                model.endDosiTalk()
            }
            .onChange(of: model.dosi.items.last?.id) { see() }
            .onChange(of: scenePhase) { _, _ in
                view(canvas, while: shown)
                follow(canvas)
            }
            .onChange(of: model.lock.locked) { _, _ in
                view(canvas, while: shown)
                follow(canvas)
            }
            .onChange(of: canvas?.id) { _, _ in view(canvas, while: shown) }
            .onChange(of: canvas?.canOpen) { _, _ in view(canvas, while: shown) }
            .onChange(of: canvas?.canvas?.open) { _, _ in follow(canvas) }
            .onChange(of: canvas?.canvas?.change) { _, _ in follow(canvas) }
            .onChange(of: canvas.map { model.sessions.canvas.watchingWindow($0) }) { _, watching in
                if watching == true { openCanvas = canvas?.id }
            }
            .onChange(of: openCanvas) { _, open in
                view(canvas, while: shown)
                if open != nil {
                    arrival = nil
                } else if !model.dosi.draft.isEmpty {
                    composing = true
                }
            }
            .task(id: arrival) {
                guard arrival != nil, !voiceOver else { return }
                try? await Task.sleep(for: CanvasBanner.stay)
                if !Task.isCancelled {
                    arrival = nil
                }
            }
    }

    private func view(_ canvas: RuntimeSession?, while shown: Bool) {
        let active = shown && scenePhase == .active && !model.lock.locked
        let wanted = active ? openCanvas ?? canvas.flatMap { $0.canOpen ? $0.id : nil } : nil
        guard wanted != viewing else { return }
        model.view(dosiCanvas: wanted, insteadOf: viewing)
        viewing = wanted
    }

    private func follow(_ canvas: RuntimeSession?) {
        guard shown, scenePhase == .active, !model.lock.locked, let canvas else { return }
        let store = model.sessions.canvas
        for news in store.news(canvas) {
            switch news {
            case let .shown(shown) where openCanvas == canvas.id:
                store.reveal(shown, in: canvas)
            case .shown:
                arrival = news
            case .changed where openCanvas == nil && !store.isShut(canvas.id):
                arrival = news
            case .changed:
                break
            }
        }
    }

    private func see() {
        guard shown, let last = model.dosi.items.last else { return }
        if case .person = last.body {
            return
        }
        model.dosi.see()
    }
}

private struct DosiNewChat: View {
    @Environment(AppModel.self) private var model
    @State private var asking = false

    var body: some View {
        IconButton(title: "New chat", symbol: .compose, identifier: "dosi.new", size: 32) { asking = true }
            .disabled(!model.dosiConnected)
            .confirmationDialog("Start a new chat?", isPresented: $asking, titleVisibility: .visible) {
                Button("Start new chat", role: .destructive) { model.dosi.renew() }
                    .accessibilityIdentifier("dosi.new.start")
            } message: {
                Text("Dosi forgets this chat, here and on your other computers.")
            }
    }
}
