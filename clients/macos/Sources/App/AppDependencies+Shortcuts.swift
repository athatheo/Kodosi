import AppKit
import KodosiBridge
import KodosiDesign

extension AppDependencies {
    func startShortcuts() {
        guard shortcutMonitor == nil else { return }
        shortcutMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            self?.workbench.keepShown()
            return self?.handleKey(event) == true ? nil : event
        }
    }

    private func handleKey(_ event: NSEvent) -> Bool {
        if let recorder = shortcutRecorder {
            return recorder(event)
        }
        guard let chord = KeyChord(event: event), chord.canBeShortcut, let (action, number) = settings.shortcuts.match(chord),
              let window = event.window, let place = AppWindow(window)
        else { return false }
        let inNotes = place == .notes
        guard chord.key != "↩" || !(inNotes || window.firstResponder is NSText) else { return false }
        guard canPerform(action) else {
            // Unhandled Minimize keys would reach the menus' Close item and close the window.
            return action.actsOnStage && (inNotes || workbench.stageTakesKeys && workbench.section != .sessions)
        }
        DispatchQueue.main.async { self.perform(action, number: number) }
        return true
    }

    func canPerform(_ action: AppShortcut) -> Bool {
        guard accountKnown else { return false }
        if notesFront {
            return switch action {
            case .notes, .close, .newTerminal, .sameAgent, .quickTerminal, .resume, .goTo, .settings: true
            default: false
            }
        }
        let shown = workbench.stageTakesKeys && workbench.section == .sessions
        let selected = shown && workbench.selectedSessionId != nil
        let staged = shown && !workbench.stagedSessionIds.isEmpty
        return switch action {
        case .details, .zoom, .minimize: selected
        case .share: workbench.stageTakesKeys && sessionInFront != nil
        case .previousTerminal, .nextTerminal, .numberedTerminal: staged
        case .leftTerminal, .rightTerminal, .upTerminal, .downTerminal: selected
        case .close: workbench.stageTakesKeys
        case .dosi: workbench.dosiOn
        case .stopDosi: dosi.busy && workbench.dosiOpen
        case .notes: notes.notebook != nil
        default: true
        }
    }

    func perform(_ action: AppShortcut, number: Int? = nil) {
        if notesFront, action != .notes, action != .close {
            showWindow()
        }
        switch action {
        case .newTerminal: openLauncher()
        case .sameAgent: openQuickTerminal(like: selectedAgentTerminal)
        case .quickTerminal: openQuickTerminal()
        case .resume: workbench.showsHistory = true
        case .close where notesFront: closeNotesWindow()
        case .close: closeSelected()
        case .goTo: workbench.showsPalette.toggle()
        case .sidebar: workbench.sidebarCollapsed.toggle()
        case .dosi: toggleDosi()
        case .stopDosi: dosi.stop()
        case .notes: toggleNotes()
        case .settings: workbench.section = .settings
        case .fullScreen: AppWindow.main.window?.toggleFullScreen(nil)
        case .minimize, .zoom, .details: performOnSelected(action)
        case .share: share()
        default: move(action, number: number)
        }
    }

    func openNotes() {
        if notes.notebook != nil {
            showNotesWindow()
        }
    }

    private func toggleNotes() {
        if notesFront {
            closeNotesWindow()
        } else {
            openNotes()
        }
    }

    private func performOnSelected(_ action: AppShortcut) {
        guard let selected = workbench.selectedSessionId else { return }
        switch action {
        case .minimize: dismissSession(selected)
        case .zoom: workbench.toggleFocus(selected)
        default: workbench.detailsSessionId = selected
        }
    }

    private var sessionInFront: RuntimeSession? {
        let id: String? = switch workbench.section {
        case .sessions: workbench.selectedSessionId
        case .projects: workbench.selectedProjectId.flatMap { projectWorkspaces[$0]?.selectedTerminal }
        case .people, .settings: nil
        }
        return id.flatMap { isShown($0) ? session($0) : nil }
    }

    private func share() {
        guard let session = sessionInFront else { return }
        if session.isOwner {
            workbench.sharingSessionId = session.id
        } else {
            workbench.detailsSessionId = session.id
        }
    }

    private func move(_ action: AppShortcut, number: Int?) {
        switch action {
        case .previousTerminal: workbench.selectAdjacentSession(offset: -1)
        case .nextTerminal: workbench.selectAdjacentSession(offset: 1)
        case .leftTerminal: selectSession(.left)
        case .rightTerminal: selectSession(.right)
        case .upTerminal: selectSession(.up)
        case .downTerminal: selectSession(.down)
        default: selectSession(number: number ?? 1)
        }
    }

    private func closeSelected() {
        let main = AppWindow.main.window
        let window = NSApp.keyWindow ?? main
        if window === main, workbench.section == .sessions, let selected = workbench.selectedSessionId,
           workbench.stagedSessionIds.contains(selected)
        {
            workbench.closeRequest = selected
        } else {
            window?.performClose(nil)
        }
    }

    private func selectSession(number: Int) {
        let staged = workbench.stagedSessionIds
        guard !staged.isEmpty else { return }
        workbench.showSession(number == 9 ? staged[staged.count - 1] : staged[min(number, staged.count) - 1])
    }

    private func selectSession(_ direction: SessionTilesLayout.Direction) {
        guard workbench.focusedSessionId == nil, let room = workbench.tileRoom,
              let selected = workbench.selectedSessionId,
              let index = workbench.stagedSessionIds.firstIndex(of: selected),
              let next = SessionTilesLayout.neighbor(
                  of: index, count: workbench.stagedSessionIds.count, in: CGRect(origin: .zero, size: room), direction,
              )
        else { return }
        workbench.selectSession(workbench.stagedSessionIds[next])
    }
}
