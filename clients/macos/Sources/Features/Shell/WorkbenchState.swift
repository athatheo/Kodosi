import Foundation
import KodosiBridge
import KodosiKit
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

    static let sidebarWidths: ClosedRange<CGFloat> = 220 ... 380
    static let dosiWidths: ClosedRange<CGFloat> = 340 ... 640
    var section: Section = .sessions
    var settingsSection: SettingsSection = .terminal
    private(set) var selectedSessionId: String?

    /// Counts the times that a person picked a terminal, also one that was picked already.
    private(set) var picks = 0
    private(set) var stagedSessionIds: [String] = []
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
    private(set) var focusedSessionId: String?
    var detailsSessionId: String?
    var sharingSessionId: String?
    var showsHistory = false
    var historyProvider: Provider = .claude
    var showsMachines = false
    /// The computer that the sheet of the person's computers shows. `nil` is this Mac.
    var shownMachine: String?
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

    private let defaults: UserDefaults
    private let canvas: CanvasStore
    private var accountKey: String?
    /// The stage as the rules of the runtime keep it between two steps.
    @ObservationIgnored private var stage = Data()
    @ObservationIgnored private var saved: NSDictionary = [:]
    /// The rules heard that the person uses the shown terminal, and nothing happened since.
    @ObservationIgnored private var keptShown = false
    @ObservationIgnored private var known: [String: RuntimeSession] = [:]
    @ObservationIgnored private var unfolding: Task<Void, Never>?

    init(defaults: UserDefaults, canvas: CanvasStore = CanvasStore(commands: CommandSink())) {
        self.defaults = defaults
        self.canvas = canvas
        stageLayout = defaults.string(forKey: "stage.layout").flatMap(StageLayout.init) ?? .single
        stage = Data(#"{"layout":"\#(stageLayout.rawValue)"}"#.utf8)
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
        session.isConnected && session.shownFace == .chat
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
        picks += 1
        step(["type": "select", "id": id])
    }

    /// The person uses the terminal on the stage, so a terminal that comes back later does not take its place.
    func keepShown() {
        guard !keptShown else { return }
        step(["type": "keepShown"])
    }

    func showMachines(_ computer: String? = nil) {
        shownMachine = computer
        showsMachines = true
    }

    func showAccount(focusingCode: Bool = false) {
        settingsSection = .devices
        section = .settings
        focusesDeviceCode = focusingCode
    }

    /// Whether the stage takes the terminal: it is there, a place is free, or a terminal out of sight can make room.
    func hasRoom(for id: String) -> Bool {
        !step(showing(id), dry: true).contains { $0["type"] as? String == "full" }
    }

    /// Opens the terminal on the stage and returns the terminal that made room for it.
    @discardableResult
    func showSession(_ id: String, inProject projectId: String? = nil) -> String? {
        guard hasRoom(for: id) else { return nil }
        section = projectId == nil ? .sessions : .projects
        if let projectId {
            selectedProjectId = projectId
        }
        picks += 1
        return step(showing(id)).first { $0["type"] as? String == "madeRoom" }?["id"] as? String
    }

    private func showing(_ id: String) -> [String: Any] {
        ["type": "show", "id": id, "origin": origin(of: id), "showsCanvas": known[id].map(canvas.showsSomething) == true]
    }

    private func origin(of id: String) -> [String: Any] {
        ["owner": known[id]?.ownerUserId as Any? ?? NSNull(), "host": known[id]?.hostDeviceId as Any? ?? NSNull()]
    }

    func dismissSession(_ id: String) {
        step(["type": "dismiss", "id": id])
    }

    func selectAdjacentSession(offset: Int) {
        guard !stagedSessionIds.isEmpty else { return }
        picks += 1
        step(["type": "step", "offset": offset])
    }

    func setStageLayout(_ layout: StageLayout) {
        step(["type": "layout", "layout": layout.rawValue])
    }

    func toggleFocus(_ id: String) {
        picks += 1
        step(["type": "focus", "id": id])
    }

    func noteClosing(_ id: String) {
        step(["type": "closing", "id": id])
    }

    func cancelClosing(_ id: String) {
        step(["type": "notClosing", "id": id])
    }

    func switchAccount(_ userId: String?) {
        let key = "stage." + (userId.map { Data($0.utf8).base64EncodedString() } ?? "local")
        accountKey = nil
        known = [:]
        step([
            "type": "account", "terminals": defaults.stringArray(forKey: key) ?? [],
            "selected": defaults.string(forKey: key + ".selected") as Any? ?? NSNull(),
            "pins": defaults.stringArray(forKey: key + ".pins") ?? [],
        ])
        accountKey = key
        detailsSessionId = nil
        sharingSessionId = nil
        selectedProjectId = nil
        showsHistory = false
        showsMachines = false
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
        known = current
        let effects = step(["type": "sessions", "sessions": sessions.map { session -> [String: Any] in
            [
                "id": session.id, "owner": session.ownerUserId as Any? ?? NSNull(), "host": session.hostDeviceId as Any? ?? NSNull(),
                "local": session.kind == .local, "hidden": session.hidden, "restoredFrom": session.restoredFrom as Any? ?? NSNull(),
                "showsCanvas": canvas.showsSomething(session),
            ]
        }])
        notedOutside.formIntersection(current.keys)
        dismissedNotes = dismissedNotes.filter { current[$0.key] != nil }
        if let id = sharingSessionId, current[id] == nil {
            sharingSessionId = nil
        }
        if let id = detailsSessionId, current[id] == nil {
            detailsSessionId = nil
        }
        return effects.first { $0["type"] as? String == "arrived" }?["ids"] as? [String] ?? []
    }

    func isPinned(_ id: String) -> Bool {
        pinnedSessionIds.contains(id)
    }

    func togglePin(_ id: String) {
        step(["type": "pin", "id": id, "origin": origin(of: id)])
    }

    func arrangePins(_ ids: [String]) {
        step(["type": "arrangePins", "ids": ids])
    }

    /// Takes the stage one step by the rules that every desktop app follows, shows the result and saves it.
    @discardableResult
    private func step(_ asked: [String: Any], dry: Bool = false) -> [[String: Any]] {
        guard let action = try? JSONSerialization.data(withJSONObject: asked) else { return [] }
        var out = [UInt8](repeating: 0, count: 16384)
        func run() -> Int {
            stage.withUnsafeBytes { before in
                action.withUnsafeBytes { asked in
                    Int(kodosi_stage_step(
                        before.bindMemory(to: UInt8.self).baseAddress, UInt(before.count),
                        asked.bindMemory(to: UInt8.self).baseAddress, UInt(asked.count), &out, UInt(out.count),
                    ))
                }
            }
        }
        var length = run()
        if length > out.count {
            out = [UInt8](repeating: 0, count: length)
            length = run()
        }
        guard (0 ... out.count).contains(length),
              let reply = try? JSONSerialization.jsonObject(with: Data(out.prefix(length))) as? [String: Any],
              let next = reply["stage"] as? [String: Any], let stepped = try? JSONSerialization.data(withJSONObject: next)
        else { return [] }
        let effects = reply["effects"] as? [[String: Any]] ?? []
        guard !dry else { return effects }
        stage = stepped
        keptShown = asked["type"] as? String == "keepShown"
        show(next)
        for effect in effects where effect["type"] as? String == "canvasClosed" {
            (effect["id"] as? String).map(canvas.closeCanvas)
        }
        if let saved = reply["saved"] as? [String: Any] {
            save(saved)
        }
        return effects
    }

    private func show(_ next: [String: Any]) {
        let staged = next["staged"] as? [String] ?? []
        let left = stagedSessionIds.filter { !staged.contains($0) }
        if stagedSessionIds != staged {
            stagedSessionIds = staged
        }
        let layout = (next["layout"] as? String).flatMap(StageLayout.init) ?? .single
        if stageLayout != layout {
            stageLayout = layout
            defaults.set(layout.rawValue, forKey: "stage.layout")
        }
        let (selected, focused, open) = (next["selected"] as? String, next["focused"] as? String, next["canvas"] as? String)
        if selectedSessionId != selected {
            selectedSessionId = selected
        }
        if focusedSessionId != focused {
            focusedSessionId = focused
        }
        if canvasSessionId != open {
            canvasSessionId = open
        }
        if open == nil, canvasWide {
            canvasWide = false
        }
        let pins = next["pins"] as? [String] ?? []
        if pinnedSessionIds != pins {
            pinnedSessionIds = pins
        }
        if let id = detailsSessionId, left.contains(id) {
            detailsSessionId = nil
        }
        if let id = sharingSessionId, left.contains(id) {
            sharingSessionId = nil
        }
    }

    private func save(_ saved: [String: Any]) {
        let before = self.saved
        self.saved = saved as NSDictionary
        guard let accountKey, self.saved != before else { return }
        defaults.set(saved["terminals"] as? [String] ?? [], forKey: accountKey)
        if let selected = saved["selected"] as? String {
            defaults.set(selected, forKey: accountKey + ".selected")
        } else {
            defaults.removeObject(forKey: accountKey + ".selected")
        }
        defaults.set(saved["pins"] as? [String] ?? [], forKey: accountKey + ".pins")
    }
}

extension WorkbenchState {
    func moveStaged(_ id: String, to target: String) {
        picks += 1
        step(["type": "move", "id": id, "target": target])
    }

    func openCanvas(_ id: String, at section: CanvasSection? = nil) {
        if let session = known[id] {
            canvas.open(session, at: section)
        }
        showCanvas(id)
    }

    func showCanvas(_ id: String) {
        step(["type": "canvas", "id": id, "showsCanvas": known[id].map(canvas.showsSomething) == true])
    }

    func hideCanvas() {
        step(["type": "hideCanvas"])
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
