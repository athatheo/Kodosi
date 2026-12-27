import KodosiBridge
import KodosiDesign
import SwiftUI

struct DosiHome: View {
    @Environment(AppModel.self) private var model
    @Environment(\.openRoute) private var openRoute
    @Environment(\.openURL) private var openURL
    let back: (() -> Void)?
    let showTab: (MainTab) -> Void

    var body: some View {
        @Bindable var visits = model.visits
        DosiScreen(back: back, openCanvas: $visits.openDosiCanvas)
            .environment(place)
            .navigationDestination(for: SessionRoute.self) { SessionScreen(sessionId: $0.sessionId) }
            .navigationDestination(for: ProjectRoute.self) { ProjectScreen(projectId: $0.projectId) }
    }

    private var place: DosiPlace {
        let model = model
        return DosiPlace(
            dosi: model.dosi,
            terminal: { model.terminal(named: $0) },
            project: { model.project(named: $0) },
            sessions: { model.sessions.shown },
            projects: { model.projects.entries },
            open: open,
            show: { session, item in
                model.sessions.canvas.open(item, in: session)
                model.visits.openDosiCanvas = session.id
            },
            links: { canvas in model.links(of: canvas) { model.visits.openDosiCanvas = canvas.id } },
            send: { model.sendToDosi($0) },
            canSend: { model.dosi.status.takesMessages && model.dosiComputer != nil },
        )
    }

    private func open(_ target: DosiTarget) {
        switch model.link(to: target) {
        case let .session(session): openRoute(SessionRoute(sessionId: session.id))
        case let .project(project): openRoute(ProjectRoute(projectId: project.id))
        case .sessions: showTab(.sessions)
        case .projects: showTab(.projects)
        case let .page(url): openURL(url)
        case nil: break
        }
    }
}

private struct DosiScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @BoxFocus private var focus
    let back: (() -> Void)?
    @Binding var openCanvas: String?
    @State private var finding = false
    @State private var settings = false
    @State private var renewing = false
    @State private var width: CGFloat = 0

    var body: some View {
        let canvas = model.dosiCanvas
        DosiThread(listening: focus.isFocused || model.dosiTalk.shown?.phase == .listening, finding: $finding)
            .contentMargins(.horizontal, max(0, (width - 760) / 2), for: .scrollContent)
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
            .scrollDismissesKeyboard(.interactively)
            .safeAreaInset(edge: .bottom, spacing: 0) {
                DosiComposer(focus: focus).background(theme.colors.ground)
            }
            .background(theme.colors.ground)
            .tabPage("Dosi", inline: true)
            .toolbar {
                if let back {
                    ToolbarItem(placement: .topBarLeading) {
                        IconButton(title: "Back", symbol: .chevronLeft, identifier: "dosi.back", size: 44) {
                            focus.lower()
                            back()
                        }
                    }
                    .sharedBackgroundVisibility(.hidden)
                }
                if let canvas, canvas.canvas?.sections.isEmpty == false {
                    ToolbarItem(placement: .topBarTrailing) {
                        CanvasKey(session: canvas, canvas: model.sessions.canvas, identifier: "dosi.canvas") {
                            model.sessions.canvas.open(canvas)
                            openCanvas = canvas.id
                        }
                    }
                    .sharedBackgroundVisibility(.hidden)
                }
                ToolbarItem(placement: .topBarTrailing) {
                    IconButton(title: "Dosi settings", symbol: .settings, identifier: "dosi.settings", size: 32) {
                        focus.lower()
                        settings = true
                    }
                }
                .sharedBackgroundVisibility(.hidden)
                if model.dosi.hasItems {
                    ToolbarItem(placement: .topBarTrailing) {
                        Menu {
                            Button("Find in chat", icon: .search) { finding.toggle() }
                                .accessibilityIdentifier("dosi.find")
                            Button("New chat", icon: .compose) { renewing = true }
                                .accessibilityIdentifier("dosi.new")
                        } label: {
                            ActionsKey().touchTarget()
                        }
                        .accessibilityLabel(Text("More"))
                        .accessibilityIdentifier("dosi.more")
                        .confirmationDialog("Start a new chat?", isPresented: $renewing, titleVisibility: .visible) {
                            Button("Start new chat", role: .destructive) { model.dosi.renew() }
                                .accessibilityIdentifier("dosi.new.start")
                        } message: {
                            Text("Dosi forgets this chat, here and on your other computers.")
                        }
                    }
                    .sharedBackgroundVisibility(.hidden)
                }
            }
            .sheet(isPresented: $settings) { DosiSettingsSheet() }
            .overlay(alignment: .top) {
                CanvasBanner(session: canvas, seen: model.visits.onDosi && model.inFront, open: Binding {
                    openCanvas != nil && openCanvas == canvas?.id
                } set: { openCanvas = $0 ? canvas?.id : nil })
                    .padding(8)
            }
            .fullScreenCover(isPresented: Binding { openCanvas != nil } set: { open in
                if !open {
                    openCanvas = nil
                }
            }) {
                if let openCanvas {
                    CanvasScreen(sessionId: openCanvas)
                }
            }
            .onAppear { model.visits.onDosi = true }
            .onDisappear {
                model.visits.onDosi = false
                model.endDosiTalk()
            }
            .onChange(of: openCanvas) { _, open in
                if open == nil, !model.dosi.draft.isEmpty { focus.take() }
            }
    }
}
