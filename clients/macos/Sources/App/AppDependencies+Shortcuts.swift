import AppKit
import KodosiBridge
import KodosiDesign

extension AppDependencies {
    /// True when the event goes no further: it is a shortcut, or it waits for the session that the person picked.
    func takes(_ event: NSEvent) -> Bool {
        guard event.type == .keyDown else {
            keys.typeAhead.interrupt()
            return false
        }
        return handleKey(event) || keys.takes(event, covered: sheet != nil)
    }

    private func handleKey(_ event: NSEvent) -> Bool {
        if let recorder = keyMonitor.recorder {
            return recorder(event)
        }
        if event.keyCode == 53, event.modifierFlags.intersection(.deviceIndependentFlagsMask).isEmpty, leavesPage(in: event.window) {
            workbench.leavePage()
            return true
        }
        guard let chord = KeyChord(event: event), chord.canBeShortcut, let (action, number) = settings.shortcuts.match(chord),
              let window = event.window, let place = AppWindow(window)
        else { return false }
        let inNotes = place == .notes
        guard chord.key != "↩" || !(inNotes || window.firstResponder is NSText) else { return false }
        // There it is for a new note.
        guard chord != KeyChord("n") || !inNotes else { return false }
        keys.typeAhead.interrupt()
        guard canPerform(action) else {
            return action.actsOnStage && (inNotes || workbench.keyboard.stageTakesKeys && (workbench.section != .sessions || showsDosiCanvas))
        }
        if action.movesKeys {
            perform(action, number: number)
        } else {
            DispatchQueue.main.async { self.perform(action, number: number) }
        }
        return true
    }

    /// Escape leaves Settings and Friends where nothing else takes it: no sheet, palette or popover is open, and
    /// no field is being written in.
    private func leavesPage(in window: NSWindow?) -> Bool {
        guard let window, AppWindow(window) == .main, workbench.section == .settings || workbench.section == .people else { return false }
        return workbench.keyboard.stageTakesKeys && !window.hasKodosiOverlay && !(window.firstResponder is NSText)
    }

    func showsShortcut(_ action: AppShortcut) -> Bool {
        dosi.status.on || (action != .dosi && action != .stopDosi)
    }

    func canPerform(_ action: AppShortcut) -> Bool {
        // A sheet in front keeps the window. Only the launcher gives way, and its words wait in its draft.
        guard accountKnown, !action.opensOver || [nil, .opened(.launcher)].contains(sheet) else { return false }
        if windows.notesFront {
            return switch action {
            case .notes, .close, .newTerminal, .sameAgent, .quickTerminal, .resume, .goTo, .settings: true
            default: false
            }
        }
        let shown = workbench.keyboard.stageTakesKeys && workbench.section == .sessions && !showsDosiCanvas
        let selected = shown && stage.selected != nil
        let staged = shown && !stage.staged.isEmpty
        return switch action {
        case .details, .zoom, .minimize: selected
        case .share: sessionInFront != nil
        case .findInChat: findTarget != nil
        case .recordMeeting: meetingInFront != nil && !listener.busy && !listener.recordingOnHost
        case .face: sessionInFront?.canSwitchFace == true
        case .canvas, .canvasFiles: canvasInFront != nil
        case .canvasBrowser: canvasInFront?.session.canControl == true
        case .previousTerminal, .nextTerminal, .numberedTerminal: staged
        case .leftTerminal, .rightTerminal, .upTerminal, .downTerminal: selected
        case .layout: shown
        case .close: workbench.keyboard.stageTakesKeys
        case .newProject: account.isReady
        case .dosi: dosi.status.on
        case .stopDosi: dosi.status.busy && workbench.sidebar.dosiOpen
        case .notes: notes.notebook != nil
        default: true
        }
    }

    func perform(_ action: AppShortcut, number: Int? = nil) {
        if windows.notesFront, action != .notes, action != .close {
            windows.showMain()
        }
        switch action {
        case .newTerminal: openLauncher()
        case .sameAgent: openQuickTerminal(like: selectedAgentTerminal)
        case .quickTerminal: openQuickTerminal()
        case .resume: workbench.overlay = .history
        case .close where windows.notesFront: windows.closeNotes()
        case .close where showsDosiCanvas: workbench.dosiCanvasShown = false
        case .close: closeSelected()
        case .goTo: if workbench.overlay == .palette { workbench.overlay = nil } else { openField(in: .palette) }
        case .newProject: openField(in: .newProject)
        case .machines: workbench.showMachines()
        case .friends: workbench.togglePage(.people)
        case .sidebar: workbench.sidebar.collapsed.toggle()
        case .dosi: toggleDosi()
        case .stopDosi: dosi.stop()
        case .notes: toggleNotes()
        case .settings: workbench.togglePage(.settings)
        case .fullScreen: AppWindow.main.window?.toggleFullScreen(nil)
        case .minimize, .zoom, .details: performOnSelected(action)
        case .share: share()
        case .findInChat: workbench.request = findTarget.map { .find($0) }
        case .recordMeeting: workbench.overlay = meetingInFront.map(WorkbenchState.Overlay.meeting)
        case .face: switchFace()
        case .canvas: showCanvas(at: nil)
        case .canvasFiles: showCanvas(at: .files)
        case .canvasBrowser: showCanvas(at: .browser)
        case .layout: stage.setLayout(stage.layout == .single ? .grid : .single)
        default: move(action, number: number)
        }
    }

    /// Opens a place whose field takes the keyboard. What the person types from now on is for that field.
    func openField(in place: WorkbenchState.Overlay) {
        guard workbench.overlay != place else { return }
        keys.holdForField()
        workbench.overlay = place
    }

    func openNotes() {
        if notes.notebook != nil {
            windows.openNotes()
        }
    }

    private func toggleNotes() {
        if windows.notesFront {
            windows.closeNotes()
        } else {
            openNotes()
        }
    }

    private func performOnSelected(_ action: AppShortcut) {
        guard let selected = stage.selected else { return }
        switch action {
        case .minimize: stage.dismiss(selected)
        case .zoom: stage.toggleFocus(selected)
        default: workbench.overlay = .details(selected)
        }
    }

    /// The session a command acts on: the one in front, unless a sheet or Dosi's canvas covers it.
    private var sessionInFront: RuntimeSession? {
        workbench.keyboard.stageTakesKeys && !showsDosiCanvas ? frontSessionId.flatMap(session) : nil
    }

    /// What a meeting recorded from the menu bar is for: the agent of the session in front, on this Mac.
    private var meetingInFront: MeetingTarget? {
        sessionInFront.flatMap(MeetingTarget.init)
    }

    /// Dosi takes Find while the keyboard is in its panel or no session is in front. Otherwise the chat of that session does.
    private var findTarget: WorkbenchState.FindTarget? {
        guard !CanvasCodeSession.hasKeys(in: AppWindow.main.window) else { return nil }
        let session = sessionInFront
        if workbench.sidebar.showsDosi, !dosi.items.isEmpty, workbench.keyboard.writing == .dosi || session == nil {
            return .dosi
        }
        guard let session, session.showsChat, !session.showsChatProgress else { return nil }
        return .session(session.id)
    }

    private var canvasInFront: (session: RuntimeSession, place: CanvasPlace)? {
        guard let session = sessionInFront else { return nil }
        if workbench.section == .projects, let project = workbench.selectedProjectId {
            return (session, canvasPlace(in: workbench.workspace(of: project), showing: session))
        }
        return (session, stageCanvasPlace)
    }

    private func switchFace() {
        guard let session = sessionInFront, session.canSwitchFace else { return }
        pick(session.shownFace == .chat ? .terminal : .chat, of: session)
    }

    /// Opens the canvas of the session in front at a kind, or opens and hides it when no kind is named.
    private func showCanvas(at section: CanvasSection?) {
        guard let (session, place) = canvasInFront else { return }
        if section == nil, place.open == session.id {
            place.hide()
            return
        }
        if section == .browser {
            openBrowser(of: session)
        }
        place.show(session, section)
    }

    private func share() {
        guard let session = sessionInFront else { return }
        workbench.overlay = session.isOwner ? .share(session.id) : .details(session.id)
    }

    private func move(_ action: AppShortcut, number: Int?) {
        switch action {
        case .previousTerminal: stage.select(next: -1)
        case .nextTerminal: stage.select(next: 1)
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
        if window === main, workbench.section == .sessions, let selected = stage.selected,
           stage.staged.contains(selected)
        {
            workbench.request = .close(selected)
        } else {
            window?.performClose(nil)
        }
    }

    private func selectSession(number: Int) {
        let staged = stage.staged
        guard !staged.isEmpty else { return }
        workbench.showSession(number == 9 ? staged[staged.count - 1] : staged[min(number, staged.count) - 1])
    }

    private func selectSession(_ direction: SessionTilesLayout.Direction) {
        guard stage.focused == nil, let room = stage.room,
              let selected = stage.selected,
              let index = stage.staged.firstIndex(of: selected),
              let next = SessionTilesLayout.neighbor(
                  of: index, count: stage.staged.count, in: CGRect(origin: .zero, size: room), direction,
              )
        else { return }
        stage.select(stage.staged[next])
    }
}
