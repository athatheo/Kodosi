import KodosiBridge
import KodosiDesign
import SwiftUI

struct AppShell: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
    @State private var picture: ChatPictureViewing?

    var body: some View {
        @Bindable var workbench = deps.workbench
        ZStack {
            GroundBackdrop()
            GeometryReader { window in
                let extra = max(0, window.size.width - AppDelegate.minimumWindowSize.width)
                let limit = WorkbenchState.dosiWidths.lowerBound + extra
                let width = min(workbench.shownSidebarWidth, limit)
                HStack(spacing: 0) {
                    SidebarView(limit: limit)
                        .frame(width: width)
                        .overlay(alignment: .trailing) {
                            if !workbench.sidebarCollapsed {
                                SidebarResizeHandle(limit: limit).offset(x: 4)
                            }
                        }
                        .zIndex(1)
                    VStack(spacing: 0) {
                        destination.frame(maxWidth: .infinity, maxHeight: .infinity)
                        if deps.listener.target != nil || !workbench.dosiOpen || workbench.sidebarCollapsed,
                           deps.listener.busy || deps.listener.audioIssue != nil
                        {
                            MeetingStatus().padding(.vertical, 8)
                        }
                    }
                    .frame(minWidth: 0, maxWidth: .infinity, maxHeight: .infinity)
                    .background {
                        RaisedBackground(
                            shape: RoundedRectangle(cornerRadius: Radius.xl, style: .continuous),
                            fill: theme.colors.surface, elevation: .resting,
                        )
                    }
                    .padding([.top, .trailing, .bottom], Metrics.frameInset)
                    .background(alignment: .top) { Color.clear.frame(height: Metrics.frameInset).titleBarGap() }
                }
                .accessibilityHidden(covered)
                .overlay(alignment: .top) {
                    if !covered { notice.padding(.leading, width) }
                }
            }
            .disabled(covered)
            .onChatPictureViewing { picture = $0 }
            ChatPictureLayer(viewing: picture)
            if workbench.showsPalette {
                CommandPalette()
            }
            ZStack {
                if let sheet, sheet != .launcher {
                    sheetLayer(sheet).transition(.opacity)
                }
            }
            .animation(theme.motion.fade, value: sheet)
            .zIndex(1)
            if sheet == .launcher {
                sheetLayer(.launcher).zIndex(1)
            }
        }
        .ignoresSafeArea()
        .overlay(alignment: .top) {
            if sheet == .machines, let error = deps.errorMessage {
                errorNotice(error)
            }
        }
        .environment(\.meetingUsesMicrophone, deps.listener.busy)
        .kodosiPopoverLayer()
        .overlay {
            if deps.question == .main {
                theme.dim
                    .ignoresSafeArea()
                    .accessibilityHidden(true)
                    .transition(.opacity)
            }
        }
        .animation(theme.motion.fade, value: deps.question == .main)
        .buttonStyle(.kodosi(.secondary))
        .textFieldStyle(WellTextFieldStyle()).toggleStyle(KodosiSwitchStyle())
        .environment(\.allowScreen, AllowScreenAction { [theme] grant in
            PrivacyGuide.shared.show(grant == .recording ? .screenRecording : .accessibility, theme: theme)
        })
        .blockConfirmation(item: $workbench.blocking, name: \.name) { target in deps.people.block(handle: target.handle) }
        .onChange(of: workbench.stagedSessionIds) { _, _ in
            Task { @MainActor in deps.reconcileTerminals() }
        }
        .onChange(of: workbench.focusedSessionId) { _, _ in
            Task { @MainActor in deps.reconcileTerminals() }
        }
        .onChange(of: workbench.section) { _, _ in deps.errorMessage = nil }
        .onChange(of: workbench.selectedSessionId) { _, _ in deps.errorMessage = nil }
        .onChange(of: deps.doneMessage) { _, done in
            if done != nil {
                deps.errorMessage = nil
            }
        }
        .background(VisibleReporter())
        .onChange(of: terminalsInteractive, initial: true) { _, open in workbench.stageTakesKeys = open }
    }

    @ContentBuilder
    private var destination: some View {
        let workbench = deps.workbench
        if deps.showsDosiCanvas, let canvas = deps.dosiCanvas {
            DosiCanvas(canvas: canvas)
        } else {
            switch workbench.section {
            case .sessions:
                TilingStage(workbench: workbench)
                    .environment(\.terminalInteractionEnabled, terminalsInteractive)
            case .projects: ProjectsView()
            case .people: PeopleView()
            case .settings: SettingsView()
            }
        }
    }

    private var terminalsInteractive: Bool {
        !covered && !deps.workbench.showsPalette && deps.workbench.sharingSessionId == nil
    }

    private var covered: Bool {
        sheet != nil || picture != nil
    }

    private enum Sheet: Equatable {
        case signIn, recoveryKey, deviceOffer, report(ReportTarget), details(String), newProject, history, machines, launcher
    }

    private var sheet: Sheet? {
        let workbench = deps.workbench
        if deps.signInPresented {
            return .signIn
        }
        if deps.account.newRecoveryKey != nil {
            return .recoveryKey
        }
        if deps.account.offer != nil {
            return .deviceOffer
        }
        if let person = workbench.reporting {
            return .report(person)
        }
        if let id = workbench.detailsSessionId, deps.session(id) != nil {
            return .details(id)
        }
        if workbench.showsNewProject {
            return .newProject
        }
        if workbench.showsHistory {
            return .history
        }
        if workbench.showsMachines {
            return .machines
        }
        return workbench.launcher == nil ? nil : .launcher
    }

    @ContentBuilder
    private func sheetLayer(_ sheet: Sheet) -> some View {
        let workbench = deps.workbench
        switch sheet {
        case .signIn:
            SheetLayer(close: deps.dismissSignIn, cancel: deps.cancelSignIn) { SignInSheet() }
        case .recoveryKey:
            SheetLayer(close: {}, content: { RecoveryKeySheet(key: deps.account.newRecoveryKey ?? "", done: deps.account.dismissRecoveryKey) })
        case .deviceOffer:
            SheetLayer(close: deps.account.endOffer, content: { DeviceOfferSheet() })
        case let .report(person):
            SheetLayer(close: { workbench.reporting = nil }, content: { ReportSheet(person: person) })
        case let .details(id):
            SheetLayer(close: { workbench.detailsSessionId = nil }, content: {
                if let session = deps.session(id) {
                    SessionDetailsView(session: session)
                }
            })
        case .newProject:
            SheetLayer(close: { workbench.showsNewProject = false }, content: { NewProjectSheet() })
        case .history:
            SheetLayer(close: { workbench.showsHistory = false }, content: { HistoryView() })
        case .machines:
            SheetLayer(close: { workbench.showsMachines = false }, content: { MachinesSheet() })
        case .launcher:
            SheetLayer(close: { workbench.launcher = nil }, rises: false, framed: false, anchorHeight: 340, content: {
                AgentLauncher(
                    projectId: workbench.launcher?.projectId, defaultFolder: deps.selectedLocalDirectory,
                    started: { workbench.launcher = nil }, close: { workbench.launcher = nil },
                )
            })
        }
    }

    private var notice: some View {
        ZStack {
            if deps.updateRequired, !deps.updateNoticeDismissed {
                NoticePill(message: String(localized: "This version of Kodosi is too old for the server. Update Kodosi."),
                           identifier: "shell.update", action: deps.updater.started ? { deps.updater.restart() } : nil,
                           actionTitle: Text(verbatim: deps.updater.actionTitle), dismiss: { deps.updateNoticeDismissed = true })
                    .padding(.top, Metrics.frameInset + 10)
                    .transition(.move(edge: .top).combined(with: .opacity))
            } else if let done = deps.doneMessage {
                NoticePill(message: done, identifier: "shell.done", sign: .status(.done)) { deps.doneMessage = nil }
                    .padding(.top, Metrics.frameInset + 10)
                    .transition(.move(edge: .top).combined(with: .opacity))
                    .task(id: done) {
                        AccessibilityNotification.Announcement(done).post()
                        try? await Task.sleep(for: .seconds(6))
                        if !Task.isCancelled, deps.doneMessage == done {
                            deps.doneMessage = nil
                        }
                    }
            } else if let error = deps.errorMessage {
                errorNotice(error)
            } else if let device = deps.deviceNotice {
                NoticePill(message: device.message, identifier: "shell.devices", sign: .status(.hand), action: deps.openDeviceNotice,
                           actionTitle: Text(device.actionTitle), dismiss: deps.dismissDeviceNotice)
                    .padding(.top, Metrics.frameInset + 10)
                    .transition(.move(edge: .top).combined(with: .opacity))
            }
        }
        .animation(theme.motion.spring, value: deps.errorMessage)
        .animation(theme.motion.spring, value: deps.doneMessage)
        .animation(theme.motion.spring, value: deps.updateRequired && !deps.updateNoticeDismissed)
        .animation(theme.motion.spring, value: deps.deviceNotice)
    }

    private func errorNotice(_ error: String) -> some View {
        NoticePill(message: error, identifier: "shell.error") { deps.errorMessage = nil }
            .padding(.top, Metrics.frameInset + 10)
            .transition(.move(edge: .top).combined(with: .opacity))
            .task(id: error) {
                AccessibilityNotification.Announcement(error).post()
                guard !voiceOver else { return }
                try? await Task.sleep(for: .seconds(8))
                if !Task.isCancelled, deps.errorMessage == error {
                    deps.errorMessage = nil
                }
            }
    }
}

private extension DeviceNotice {
    var message: String {
        switch self {
        case let .reset(reset):
            String(localized: "\(reset.deviceLabel) asked to start fresh. Stop it unless you asked for it.")
        case let .requests(requests) where requests.count == 1:
            String(localized: "\(requests[0]) wants to use your account.")
        case let .requests(requests):
            String(localized: "\(requests.count) devices want to use your account.")
        case .approvalNeeded:
            String(localized: "This Mac needs approval before it can share.")
        case .approvalWaiting:
            String(localized: "This Mac waits for approval from another of your devices.")
        }
    }

    var actionTitle: LocalizedStringKey {
        switch self {
        case .reset: "Review…"
        case .requests: "Approve…"
        case .approvalNeeded: "Open Settings"
        case .approvalWaiting: "Show code"
        }
    }
}

private struct VisibleReporter: View {
    @Environment(AppDependencies.self) private var deps

    var body: some View {
        Color.clear
            .onChange(of: deps.shownSessionIds, initial: true) { _, _ in
                Task { @MainActor in deps.reportVisible() }
            }
            .onChange(of: deps.frontSessionId) { _, _ in deps.followCanvas() }
            .onChange(of: deps.viewedDosiCanvas, initial: true) { _, _ in deps.viewDosiCanvas() }
            .onChange(of: deps.dosi.canvases) { _, _ in
                deps.observeCanvases()
                deps.followDosiCanvas()
            }
            .onChange(of: deps.workbench.dosiComposing) { _, _ in deps.followDosiCanvas() }
    }
}
