import KodosiBridge
import KodosiDesign
import SwiftUI

struct AppShell: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var picture: ChatPictureViewing?

    var body: some View {
        @Bindable var workbench = deps.workbench
        let sheet = deps.sheet
        ZStack {
            GroundBackdrop()
            GeometryReader { window in
                let extra = max(0, window.size.width - AppDelegate.minimumWindowSize.width)
                let limit = SidebarState.dosiWidths.lowerBound + extra
                let width = min(workbench.sidebar.shownWidth, limit)
                HStack(spacing: 0) {
                    SidebarView(limit: limit)
                        .frame(width: width)
                        .overlay(alignment: .trailing) {
                            if !workbench.sidebar.collapsed {
                                SidebarResizeHandle(limit: limit).offset(x: 4)
                            }
                        }
                        .zIndex(1)
                    VStack(spacing: 0) {
                        destination.frame(maxWidth: .infinity, maxHeight: .infinity)
                            .environment(\.terminalInteractionEnabled, terminalsInteractive)
                            .environment(\.takesKeys, workbench.keyboard.writing == nil)
                        if deps.listener.target != nil || !workbench.sidebar.showsDosi,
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
            if workbench.overlay == .palette {
                CommandPalette()
            }
            ZStack {
                if let sheet, sheet != .opened(.launcher) {
                    sheetLayer(sheet).transition(.opacity)
                }
            }
            .animation(theme.motion.fade, value: sheet)
            .zIndex(1)
            if let sheet, sheet == .opened(.launcher) {
                sheetLayer(sheet).zIndex(1)
            }
        }
        .ignoresSafeArea()
        .overlay(alignment: .top) {
            if sheet == .opened(.machines) {
                NoticeBanner().padding(.top, Metrics.frameInset + 10)
            }
        }
        .environment(\.meetingUsesMicrophone, deps.listener.busy)
        .kodosiPopoverLayer()
        .overlay {
            if deps.windows.question == .main {
                theme.dim
                    .ignoresSafeArea()
                    .accessibilityHidden(true)
                    .transition(.opacity)
            }
        }
        .animation(theme.motion.fade, value: deps.windows.question == .main)
        .buttonStyle(.kodosi(.secondary))
        .textFieldStyle(WellTextFieldStyle()).toggleStyle(KodosiSwitchStyle())
        .environment(\.allowScreen, AllowScreenAction { [theme] grant in
            PrivacyGuide.shared.show(grant == .recording ? .screenRecording : .accessibility, theme: theme)
        })
        .asksBeforeBlocking($workbench.blocking)
        .environment(\.personActions, PersonActions(block: { workbench.blocking = $0 }, report: { workbench.overlay = .report($0) }))
        .onChange(of: terminalsInteractive, initial: true) { _, open in workbench.keyboard.stageTakesKeys = open }
    }

    @ContentBuilder
    private var destination: some View {
        let workbench = deps.workbench
        if deps.showsDosiCanvas, let canvas = deps.dosiCanvas {
            DosiCanvas(canvas: canvas)
        } else {
            switch workbench.section {
            case .sessions:
                TilingStage(stage: deps.stage)
            case .projects: ProjectsView()
            case .people: PeopleView()
            case .settings: SettingsView()
            }
        }
    }

    private var terminalsInteractive: Bool {
        switch deps.workbench.overlay {
        case .palette, .share: false
        default: !covered
        }
    }

    private var covered: Bool {
        deps.sheet != nil || picture != nil
    }

    @ContentBuilder
    private func sheetLayer(_ sheet: AppSheet) -> some View {
        let close = { deps.workbench.overlay = nil }
        switch sheet {
        case .signIn:
            SheetLayer(close: deps.dismissSignIn, cancel: deps.cancelSignIn) { SignInSheet() }
        case .recoveryKey:
            SheetLayer(close: {}, content: { RecoveryKeySheet(key: deps.account.newRecoveryKey ?? "", done: deps.account.dismissRecoveryKey) })
        case .deviceOffer:
            SheetLayer(close: deps.account.endOffer, content: { DeviceOfferSheet() })
        case let .opened(.report(person)):
            SheetLayer(close: close, content: {
                ReportPerson(person) { deps.workbench.close(.report(person)) }.padding(28).frame(width: 420)
            })
        case let .opened(.details(id)):
            SheetLayer(close: close, content: {
                if let session = deps.session(id) {
                    SessionDetailsView(session: session)
                }
            })
        case let .opened(.meeting(target)):
            SheetLayer(close: close, content: {
                MeetingStart(target: target, identifier: "meeting.start") { deps.workbench.close(.meeting(target)) }
            })
        case .opened(.newProject):
            SheetLayer(close: close, content: { NewProjectSheet() })
        case .opened(.history):
            SheetLayer(close: close, content: { HistoryView() })
        case .opened(.machines):
            SheetLayer(close: close, content: { MachinesSheet() })
        case .opened(.launcher):
            SheetLayer(close: close, rises: false, framed: false, anchorHeight: 340, content: { AgentLauncher(close: close) })
        case .opened(.palette), .opened(.share):
            EmptyView()
        }
    }

    private var notice: some View {
        NoticeBanner {
            if deps.updateRequired, !deps.updateNoticeDismissed {
                NoticePill(message: String(localized: "This version of Kodosi is too old for the server. Update Kodosi."),
                           identifier: "shell.update", action: deps.updater.started ? { deps.updater.restart() } : nil,
                           actionTitle: Text(verbatim: deps.updater.actionTitle), dismiss: { deps.updateNoticeDismissed = true })
            } else if let device = deps.deviceNotice {
                NoticePill(message: device.message, identifier: "shell.devices", sign: .status(.hand), action: deps.openDeviceNotice,
                           actionTitle: Text(device.actionTitle), dismiss: deps.dismissDeviceNotice)
            }
        }
        .padding(.top, Metrics.frameInset + 10)
        .animation(theme.motion.spring, value: deps.updateRequired && !deps.updateNoticeDismissed)
        .animation(theme.motion.spring, value: deps.deviceNotice)
    }
}

enum AppSheet: Equatable {
    case signIn, recoveryKey, deviceOffer, opened(WorkbenchState.Overlay)
}

extension AppDependencies {
    /// The sheet that covers the window. What the account asks for comes before what the person opened.
    var sheet: AppSheet? {
        if signInPresented {
            return .signIn
        }
        if account.newRecoveryKey != nil {
            return .recoveryKey
        }
        if account.offer != nil {
            return .deviceOffer
        }
        switch workbench.overlay {
        case nil, .palette, .share: return nil
        case let .details(id) where session(id) == nil: return nil
        case let .meeting(target) where session(target.sessionId).flatMap(MeetingTarget.init) != target: return nil
        case let overlay?: return .opened(overlay)
        }
    }
}

private extension DeviceNotice {
    var message: String {
        switch self {
        case let .reset(reset):
            String(localized: "\(reset.deviceLabel) asked to start fresh. Stop the request unless you made it.")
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
