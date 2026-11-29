import Foundation
import KodosiBridge
import Observation

struct LauncherRequest: Equatable {
    var projectId: String?
}

struct LauncherDraft: Equatable {
    var prompt = ""
    var folder: String?
    var remoteFolders: [String: String] = [:]
}

@Observable
final class WorkbenchState {
    enum Section {
        case sessions, projects, people, settings
    }

    enum StageLayout: String {
        case single, grid
    }

    enum SettingsSection: String, CaseIterable { case terminal, agents, dosi, browser, documents, devices, general, shortcuts }

    static let maximumStagedSessions = 6
    static let sidebarWidths: ClosedRange<CGFloat> = 220 ... 380
    static let dosiWidths: ClosedRange<CGFloat> = 340 ... 640
    var section: Section = .sessions
    var settingsSection: SettingsSection = .terminal
    var selectedSessionId: String? {
        didSet { selectedSessionId.map { looks.look(at: $0) } }
    }

    /// Counts the times that a person picked a terminal, also one that was picked already.
    private(set) var picks = 0
    var stagedSessionIds: [String] = []
    @ObservationIgnored var looks = LookOrder()
    /// The room that the terminal tiles share, in points.
    @ObservationIgnored var tileRoom: CGSize?
    /// The terminal whose tile asks now if it should close.
    var closeRequest: String?
    /// No sheet or palette covers the stage.
    var stageTakesKeys = true
    /// A question that lets someone new in waits in a sheet on the window.
    var questionShown = false
    /// The terminal whose canvas is open beside it. That terminal is alone on the stage.
    private(set) var canvasSessionId: String?
    /// The canvas fills the stage, and its terminal waits in a capsule.
    var canvasWide = false
    var canvasWidth: CGFloat?
    private(set) var stageLayout: StageLayout = .single
    var focusedSessionId: String?
    var detailsSessionId: String?
    var sharingSessionId: String?
    var showsHistory = false
    var historyProvider: Provider = .claude
    var showsPalette = false
    var showsNewProject = false
    var blocking: BlockTarget?
    var reporting: ReportTarget?
    var friendDraft = ""
    private(set) var pinnedSessionIds: [String] = []
    var launcher: LauncherRequest?
    var launcherDraft = LauncherDraft()
    var launcherFocus = 0
    var selectedProjectId: String? {
        didSet {
            if selectedProjectId == nil, section == .projects {
                section = .sessions
            }
        }
    }

    var dismissedDeviceRequests: Set<String> = []
    var dismissedReset: String?
    /// The terminals where the person dismissed the note that their agent, started by hand,
    /// does not see Kodosi.
    var notedOutside: Set<String> = []
    var dismissedNotes: [String: String] = [:]
    /// The faces that the person picked for terminals.
    private(set) var faces: [String: FacePick] = [:]
    @ObservationIgnored private var facePicks = FacePicks() {
        didSet {
            guard facePicks != oldValue else { return }
            faces = facePicks.values
            if let accountKey {
                defaults.set(facePicks.saved, forKey: accountKey + ".faces")
            }
        }
    }

    var approvalNoticeDismissed = false
    var focusesDeviceCode = false
    var sidebarCollapsed = false {
        didSet {
            defaults.set(sidebarCollapsed, forKey: "sidebar.collapsed")
            if sidebarCollapsed != oldValue {
                fold()
            }
        }
    }

    var projectsCollapsed = false {
        didSet {
            if projectsCollapsed != oldValue {
                defaults.set(projectsCollapsed, forKey: "sidebar.projects.collapsed")
            }
        }
    }

    var dosiOpen = false {
        didSet {
            defaults.set(dosiOpen, forKey: "dosi.open")
            if dosiOpen != oldValue {
                fold()
            }
        }
    }

    var dosiOn = true {
        didSet {
            if !dosiOn {
                dosiOpen = false
            }
        }
    }

    private(set) var sidebarWidth: CGFloat = Metrics.sidebarWidth
    private(set) var dosiWidth: CGFloat = Metrics.dosiWidth
    private(set) var folding = false

    private struct Departure {
        let id: String
        let owner: String?
        let host: String?
        let place: Int
        let selected: Bool
    }

    private let defaults: UserDefaults
    private let canvas: CanvasStore
    private var accountKey: String?
    private var restoredIds: [String] = []
    private var restoredSelected: String?
    /// The terminal that single view shows in place of one that went away, until that one comes back or the
    /// person picks another.
    private var standIn: String?
    /// The terminal whose canvas a person opened before it had anything to show, so it opens when it has.
    private var awaitedCanvas: String?
    /// The terminals whose canvas was open when the person went to another terminal, so it opens again when they come back.
    private var canvasesLeftOpen: Set<String> = []
    private var savedStage: [String] = []
    private var known: [String: RuntimeSession] = [:]
    private var departures: [Departure] = []
    private var closing: Set<String> = []
    @ObservationIgnored private var pinOrigins: [String: (owner: String?, host: String?)] = [:]
    @ObservationIgnored private var unfolding: Task<Void, Never>?

    init(defaults: UserDefaults, canvas: CanvasStore = CanvasStore(commands: CommandSink())) {
        self.defaults = defaults
        self.canvas = canvas
        stageLayout = defaults.string(forKey: "stage.layout").flatMap(StageLayout.init) ?? .single
        sidebarCollapsed = defaults.bool(forKey: "sidebar.collapsed")
        projectsCollapsed = defaults.bool(forKey: "sidebar.projects.collapsed")
        dosiOpen = defaults.bool(forKey: "dosi.open")
        if let width = defaults.object(forKey: "sidebar.width") as? Double {
            sidebarWidth = CGFloat(width).clamped(to: Self.sidebarWidths)
        }
        if let width = defaults.object(forKey: "dosi.width") as? Double {
            dosiWidth = CGFloat(width).clamped(to: Self.dosiWidths)
        }
    }

    var shownSidebarWidth: CGFloat {
        sidebarCollapsed ? Metrics.sidebarRailWidth : dosiOpen ? dosiWidth : sidebarWidth
    }

    var foldPlace: FoldPlace {
        sidebarCollapsed ? .rail : dosiOpen ? .slot : .row
    }

    /// The tile of the terminal shows its chat in place of its screen.
    func showsChat(_ session: RuntimeSession) -> Bool {
        session.isConnected && session.shownFace(faces[session.id]) == .chat
    }

    func resizeSidebar(to width: CGFloat) {
        if dosiOpen {
            dosiWidth = width.clamped(to: Self.dosiWidths)
            defaults.set(Double(dosiWidth), forKey: "dosi.width")
        } else {
            sidebarWidth = width.clamped(to: Self.sidebarWidths)
            defaults.set(Double(sidebarWidth), forKey: "sidebar.width")
        }
    }

    private func fold() {
        folding = true
        unfolding?.cancel()
        unfolding = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(760))
            guard !Task.isCancelled else { return }
            self?.folding = false
        }
    }

    func selectSession(_ id: String) {
        pick(id)
        if stageLayout == .single, stagedSessionIds.contains(id) {
            focusedSessionId = id
            followCanvas(to: id)
        }
        save()
    }

    private func pick(_ id: String) {
        choose(id)
        picks += 1
    }

    private func choose(_ id: String) {
        selectedSessionId = id
        keepShown()
    }

    /// The person uses the terminal on the stage, so a terminal that comes back later does not take its place.
    func keepShown() {
        guard selectedSessionId != nil else { return }
        restoredSelected = nil
        standIn = nil
    }

    func pickFace(_ face: TerminalFace, for id: String, over own: TerminalFace?) {
        var picks = facePicks
        picks.pick(face, for: id, over: own, session: known[id])
        facePicks = picks
    }

    func resume(_ provider: Provider) {
        historyProvider = provider
        showsHistory = true
    }

    func showAccount(focusingCode: Bool = false) {
        settingsSection = .devices
        section = .settings
        focusesDeviceCode = focusingCode
    }

    func showSession(_ id: String, inProject projectId: String? = nil) {
        guard stagedSessionIds.contains(id) || stagedSessionIds.count < Self.maximumStagedSessions else { return }
        section = projectId == nil ? .sessions : .projects
        if let projectId {
            selectedProjectId = projectId
        }
        pick(id)
        if !stagedSessionIds.contains(id) {
            stagedSessionIds.append(id)
        }
        if stageLayout == .single || focusedSessionId != nil {
            focusedSessionId = id
            followCanvas(to: id)
        }
        save()
    }

    func dismissSession(_ id: String) {
        looks.forget(id)
        stagedSessionIds.removeAll { $0 == id }
        if restoredSelected == id {
            restoredSelected = nil
        }
        canvasesLeftOpen.remove(id)
        if canvasSessionId == id {
            hideCanvas()
        }
        if selectedSessionId == id {
            selectedSessionId = stagedSessionIds.first
            if focusedSessionId == id || stageLayout == .single, let next = selectedSessionId {
                focusedSessionId = next
                followCanvas(to: next)
            }
        }
        if focusedSessionId == id {
            focusedSessionId = nil
        }
        if detailsSessionId == id {
            detailsSessionId = nil
        }
        if sharingSessionId == id {
            sharingSessionId = nil
        }
        save()
    }

    func selectAdjacentSession(offset: Int) {
        guard !stagedSessionIds.isEmpty else { return }
        let index = selectedSessionId.flatMap { stagedSessionIds.firstIndex(of: $0) } ?? 0
        let next = stagedSessionIds[(index + offset + stagedSessionIds.count) % stagedSessionIds.count]
        pick(next)
        if stageLayout == .single || focusedSessionId != nil {
            focusedSessionId = next
            followCanvas(to: next)
        }
        save()
    }

    func setStageLayout(_ layout: StageLayout) {
        stageLayout = layout
        defaults.set(layout.rawValue, forKey: "stage.layout")
        switch layout {
        case .grid:
            if let open = canvasSessionId {
                canvas.closeCanvas(open)
                hideCanvas()
            }
            focusedSessionId = nil
        case .single:
            if let id = selectedSessionId.flatMap({ stagedSessionIds.contains($0) ? $0 : nil }) ?? stagedSessionIds.first {
                selectedSessionId = id
                focusedSessionId = id
                followCanvas(to: id)
                save()
            }
        }
    }

    func toggleFocus(_ id: String) {
        pick(id)
        setStageLayout(canvasSessionId != nil || focusedSessionId == id ? .grid : .single)
        save()
    }

    func noteClosing(_ id: String) {
        closing.insert(id)
    }

    func cancelClosing(_ id: String) {
        closing.remove(id)
    }

    func switchAccount(_ userId: String?) {
        save()
        accountKey = "stage." + (userId.map { Data($0.utf8).base64EncodedString() } ?? "local")
        restoredIds = accountKey.flatMap { defaults.stringArray(forKey: $0) } ?? []
        restoredSelected = accountKey.flatMap { defaults.string(forKey: $0 + ".selected") }
        pinnedSessionIds = accountKey.flatMap { defaults.stringArray(forKey: $0 + ".pins") } ?? []
        facePicks = FacePicks(saved: accountKey.flatMap { defaults.data(forKey: $0 + ".faces") })
        pinOrigins = [:]
        savedStage = restoredIds
        known = [:]
        departures = []
        closing = []
        stagedSessionIds.removeAll()
        canvasSessionId = nil
        canvasWide = false
        awaitedCanvas = nil
        canvasesLeftOpen = []
        selectedSessionId = nil
        focusedSessionId = nil
        detailsSessionId = nil
        sharingSessionId = nil
        selectedProjectId = nil
        showsHistory = false
        showsPalette = false
        showsNewProject = false
        reporting = nil
        blocking = nil
        friendDraft = ""
        launcher = nil
        launcherDraft = LauncherDraft()
        dismissedDeviceRequests = []
        dismissedReset = nil
        notedOutside = []
        dismissedNotes = [:]
        approvalNoticeDismissed = false
        focusesDeviceCode = false
    }

    func reconcile(_ sessions: [RuntimeSession]) -> [String] {
        let current = Dictionary(sessions.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        let restarted = Dictionary(
            sessions.filter { $0.kind == .local }.compactMap { session in session.restoredFrom.map { ($0, session.id) } },
            uniquingKeysWith: { first, _ in first },
        )
        restoredIds = restoredIds.map { restarted[$0] ?? $0 }
        restoredSelected = restoredSelected.map { restarted[$0] ?? $0 }
        for (place, id) in stagedSessionIds.enumerated().reversed() {
            if let session = current[id], sessions.restart(of: session.id, owner: session.ownerUserId, host: session.hostDeviceId) == nil {
                continue
            }
            if let session = current[id] ?? known[id] {
                depart(session, from: place)
            } else {
                dismissSession(id)
            }
        }
        followPins(sessions, current: current, restarted: restarted)
        known = current
        if let id = canvasSessionId, current[id].map(canvas.showsSomething) != true {
            hideCanvas()
        }
        if let id = awaitedCanvas, current[id].map(canvas.showsSomething) == true {
            awaitedCanvas = nil
            if focusedSessionId == id {
                canvasSessionId = id
            }
        }
        notedOutside.formIntersection(current.keys)
        dismissedNotes = dismissedNotes.filter { current[$0.key] != nil }
        var picks = facePicks
        picks.follow(sessions)
        facePicks = picks
        canvasesLeftOpen.formIntersection(current.keys)
        closing.formIntersection(current.keys)
        let followed = follow(sessions)
        let listed = Set(sessions.filter { !$0.hidden }.map(\.id))
        let restore = Array(restoredIds.filter { listed.contains($0) }.prefix(max(0, Self.maximumStagedSessions - stagedSessionIds.count)))
        restoredIds.removeAll { current[$0] != nil }
        let rank = { (id: String) in self.savedStage.firstIndex { (restarted[$0] ?? $0) == id } ?? -1 }
        for id in restore where !stagedSessionIds.contains(id) {
            let position = stagedSessionIds.firstIndex { rank($0) > rank(id) } ?? stagedSessionIds.endIndex
            stagedSessionIds.insert(id, at: position)
        }
        select(afterRestoring: !restore.isEmpty)
        if let id = sharingSessionId, current[id] == nil {
            sharingSessionId = nil
        }
        if let id = detailsSessionId, current[id] == nil {
            detailsSessionId = nil
        }
        save()
        return followed + restore
    }

    private func select(afterRestoring restored: Bool) {
        if let target = restoredSelected, stagedSessionIds.contains(target) {
            choose(target)
            if stageLayout == .single {
                focusedSessionId = target
                followCanvas(to: target)
            }
        } else if selectedSessionId == nil, restored {
            selectedSessionId = stagedSessionIds.first
        }
        if stageLayout == .single, focusedSessionId == nil,
           let target = selectedSessionId.flatMap({ stagedSessionIds.contains($0) ? $0 : nil }) ?? stagedSessionIds.first
        {
            if selectedSessionId != target {
                standIn = target
            }
            selectedSessionId = target
            focusedSessionId = target
            followCanvas(to: target)
        }
    }

    private func depart(_ session: RuntimeSession, from place: Int) {
        if closing.remove(session.id) == nil {
            departures.append(Departure(
                id: session.id, owner: session.ownerUserId, host: session.hostDeviceId, place: place,
                selected: selectedSessionId == session.id && standIn != session.id,
            ))
            departures = Array(departures.suffix(64))
            if selectedSessionId == session.id {
                selectedSessionId = nil
            }
        }
        dismissSession(session.id)
    }

    private func follow(_ sessions: [RuntimeSession]) -> [String] {
        var followed: [String] = []
        for departure in departures.reversed() {
            guard let next = sessions.restart(of: departure.id, owner: departure.owner, host: departure.host) else { continue }
            departures.removeAll { $0.id == departure.id }
            guard !next.hidden, !stagedSessionIds.contains(next.id), stagedSessionIds.count < Self.maximumStagedSessions else { continue }
            stagedSessionIds.insert(next.id, at: min(departure.place, stagedSessionIds.count))
            if departure.selected, selectedSessionId == nil || selectedSessionId == standIn {
                standIn = nil
                selectedSessionId = next.id
                if stageLayout == .single {
                    focusedSessionId = next.id
                    followCanvas(to: next.id)
                }
            }
            followed.append(next.id)
        }
        return followed
    }

    func isPinned(_ id: String) -> Bool {
        pinnedSessionIds.contains(id)
    }

    func togglePin(_ id: String) {
        if isPinned(id) {
            pinnedSessionIds.removeAll { $0 == id }
        } else {
            pinnedSessionIds.append(id)
        }
        savePins()
    }

    private func followPins(_ sessions: [RuntimeSession], current: [String: RuntimeSession], restarted: [String: String]) {
        for id in pinnedSessionIds {
            if let session = current[id] ?? known[id] {
                pinOrigins[id] = (session.ownerUserId, session.hostDeviceId)
            }
        }
        var followed: [String] = []
        for id in pinnedSessionIds {
            let origin = pinOrigins[id]
            let next = current[id] != nil ? id
                : restarted[id] ?? origin.flatMap { sessions.restart(of: id, owner: $0.owner, host: $0.host)?.id } ?? id
            if !followed.contains(next) {
                followed.append(next)
            }
        }
        guard followed != pinnedSessionIds else { return }
        pinnedSessionIds = followed
        savePins()
    }

    private func savePins() {
        guard let accountKey else { return }
        defaults.set(Array(pinnedSessionIds.suffix(32)), forKey: accountKey + ".pins")
    }

    private func save() {
        guard let accountKey else { return }
        let pending = restoredIds.filter { !stagedSessionIds.contains($0) }
        defaults.set(Array((stagedSessionIds + pending).prefix(64)), forKey: accountKey)
        if let selected = restoredSelected ?? selectedSessionId {
            defaults.set(selected, forKey: accountKey + ".selected")
        } else {
            defaults.removeObject(forKey: accountKey + ".selected")
        }
    }
}

extension WorkbenchState {
    func moveStaged(_ id: String, to target: String) {
        guard id != target, let from = stagedSessionIds.firstIndex(of: id), let to = stagedSessionIds.firstIndex(of: target) else { return }
        stagedSessionIds.remove(at: from)
        stagedSessionIds.insert(id, at: to)
        save()
    }

    func openCanvas(_ id: String, at section: CanvasSection? = nil) {
        if let session = known[id] {
            canvas.open(session, at: section)
        }
        showCanvas(id)
    }

    func showCanvas(_ id: String) {
        choose(id)
        focusedSessionId = id
        canvasesLeftOpen.remove(id)
        if known[id].map(canvas.showsSomething) == true {
            canvasSessionId = id
            awaitedCanvas = nil
        } else {
            awaitedCanvas = id
        }
        save()
    }

    func hideCanvas() {
        canvasSessionId = nil
        canvasWide = false
        if stageLayout == .grid {
            focusedSessionId = nil
        }
    }

    private func followCanvas(to id: String) {
        guard canvasSessionId != id else { return }
        let back = canvasesLeftOpen.remove(id) != nil
        if let open = canvasSessionId {
            canvasesLeftOpen.insert(open)
        }
        if known[id].map(canvas.showsSomething) == true, back || canvasSessionId != nil {
            canvasSessionId = id
        } else {
            hideCanvas()
        }
    }
}

extension WorkbenchState {
    func openDosi() {
        guard dosiOn else { return }
        sidebarCollapsed = false
        dosiOpen = true
    }

    func closeDosi() {
        dosiOpen = false
    }

    func toggleDosi() {
        if dosiOpen, !sidebarCollapsed {
            dosiOpen = false
        } else {
            openDosi()
        }
    }

    func showDosiSettings() {
        settingsSection = .dosi
        section = .settings
    }
}
