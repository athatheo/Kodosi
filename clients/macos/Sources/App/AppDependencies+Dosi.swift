import Foundation
import KodosiBridge
import KodosiDesign

extension AppDependencies {
    func touch(by item: DosiItem) {
        guard case let .tool(tool) = item.body, let target = tool.target, target.kind == .terminal,
              let session = terminal(named: target.value) else { return }
        if dosiTouched.insert(item.id).inserted {
            if dosiTouched.count > 512 {
                dosiTouched = [item.id]
            }
            dosiTouches[session.id] = DosiTouch(count: (dosiTouches[session.id]?.count ?? 0) + 1, item: item.id, tool: tool)
        } else if dosiTouches[session.id]?.item == item.id {
            dosiTouches[session.id]?.tool = tool
        }
    }

    var dosiContext: DosiContext {
        switch workbench.section {
        case .sessions:
            return DosiContext(terminal: workbench.focusedSessionId ?? workbench.selectedSessionId)
        case .projects:
            guard let project = workbench.selectedProjectId else { return DosiContext() }
            return DosiContext(terminal: projectWorkspace(project).selectedTerminal, project: project)
        case .people, .settings:
            return DosiContext()
        }
    }

    var dosiLine: String {
        switch dosi.state {
        case .unavailable: return String(localized: "Set up Dosi")
        case .stopping: return String(localized: "Dosi is stopping")
        case .working:
            if let remote = dosi.snapshot?.remote {
                return String(localized: "Dosi is working on \(remote.computer)")
            }
            return String(localized: "Dosi is working")
        case .connecting: return String(localized: "Connecting")
        case .idle, .off:
            if !dosi.openQuestions.isEmpty {
                return String(localized: "Dosi has a question")
            }
            return dosi.unseen ? String(localized: "Dosi answered") : String(localized: "Ask Dosi")
        }
    }

    func openDosi() {
        if dosi.state == .unavailable {
            workbench.showDosiSettings()
        } else {
            workbench.openDosi()
        }
    }

    func toggleDosi() {
        if dosi.state == .unavailable {
            workbench.showDosiSettings()
        } else {
            workbench.toggleDosi()
        }
    }

    var canAskDosi: Bool {
        workbench.dosiOn && dosi.canSend
    }

    func dictateToDosi() {
        guard canAskDosi, dosiDictation.available, !listener.busy else { return }
        openDosi()
        let names = ["Dosi"] + listedSessions.map(\.name) + projects.entries.map(\.name)
        dosiDictation.dictate(
            names: names,
            append: { [weak dosi] words in
                guard let dosi else { return }
                dosi.draft = TalkWords.joined(dosi.draft, words)
            },
            send: { [weak self] words in
                guard let self, canAskDosi, dosi.attachments.preparing == 0, !dosi.sending else { return false }
                dosi.draft = TalkWords.joined(dosi.draft.trimmingCharacters(in: .whitespacesAndNewlines), words)
                sendToDosi()
                return true
            },
        )
    }

    func sendToDosi(_ text: String? = nil) {
        let context = dosiContext
        let epoch = accountEpoch
        Task {
            guard accountEpoch == epoch, canAskDosi else { return }
            do {
                if let text {
                    try await dosi.send(text, context: context)
                } else {
                    try await dosi.submit(context: context)
                }
            } catch {
                guard accountEpoch == epoch else { return }
                errorMessage = error.localizedDescription
            }
        }
    }

    func answerDosi(_ item: DosiItem, _ choices: [String]) {
        Task {
            do {
                try await dosi.answer(item, choices: choices)
            } catch { errorMessage = error.localizedDescription }
        }
    }

    func renewDosi() {
        Task {
            do {
                try await dosi.renew()
            } catch { errorMessage = error.localizedDescription }
        }
    }

    func terminal(named reference: String) -> RuntimeSession? {
        referred(reference, in: sessions, id: \.id, name: \.name)
    }

    func project(named reference: String) -> ProjectEntry? {
        referred(reference, in: projects.entries, id: \.id, name: \.name)
    }

    func open(_ target: DosiTarget) {
        switch target.kind {
        case .terminal:
            if let session = terminal(named: target.value) {
                activateSession(session.id)
            }
        case .project:
            if let project = project(named: target.value) {
                openProject(project)
            }
        case .terminals:
            workbench.section = .sessions
        case .url:
            if let url = URL(string: target.value), ["http", "https"].contains(url.scheme?.lowercased() ?? "") {
                openExternalURL(url)
            }
        case .projects, .agent, .file, .query, .command, .tool:
            break
        }
    }

    var dosiCanvas: RuntimeSession? {
        dosi.canvas(on: workbench.dosiCanvasComputer ?? dosi.snapshot?.last?.device) ?? dosi.canvases.first
    }

    var showsDosiCanvas: Bool {
        workbench.dosiOpen && workbench.dosiCanvasShown && !workbench.sidebarCollapsed && dosiCanvas != nil
    }

    var dosiCanvasNews: Bool {
        dosi.canvases.contains(where: canvas.hasNews)
    }

    var viewedDosiCanvas: String? {
        guard workbench.dosiOpen, !workbench.sidebarCollapsed, let shown = dosiCanvas, shown.kind == .remote, shown.canOpen,
              windowShown() else { return nil }
        return shown.id
    }

    func observeCanvases() {
        canvas.observe(sessions + dosi.canvases)
    }

    func toggleDosiCanvas() {
        if showsDosiCanvas {
            workbench.dosiCanvasShown = false
        } else {
            workbench.showDosiCanvas()
        }
    }

    func show(_ tool: DosiTool, on computer: String?) {
        guard let shown = dosi.canvas(showing: tool, on: computer) else { return }
        if let item = shown.canvas?.shown(by: tool, in: shown.workingDir) {
            canvas.open(item, in: shown)
        }
        workbench.showDosiCanvas(on: shown.hostDeviceId)
    }

    func followDosiCanvas() {
        guard windowShown(), workbench.dosiOpen, !workbench.sidebarCollapsed, let shown = dosiCanvas else { return }
        var open = workbench.dosiCanvasShown
        for news in canvas.news(shown) {
            let opens = switch news {
            case .shown: open || (settings.opensCanvas && workbench.dosiComposing)
            case .changed: !open && settings.opensCanvas && workbench.dosiComposing && !canvas.isShut(shown.id)
            }
            guard opens else { continue }
            canvas.reveal(news.shown, in: shown)
            workbench.showDosiCanvas()
            open = true
        }
    }

    func viewDosiCanvas() {
        let wanted = viewedDosiCanvas
        guard wanted != dosiCanvasViewed else { return }
        if let old = dosiCanvasViewed {
            commandSink.perform("session.disconnect", ["sessionId": .string(old)])
        }
        dosiCanvasViewed = wanted
        reportVisible()
        guard let wanted else { return }
        Task {
            _ = try? await commandSink.request("session.openRemote", ["sessionId": .string(wanted)])
        }
    }

    func askDosi(about words: String) {
        dosi.ask(about: words)
        workbench.askDosi()
    }
}
