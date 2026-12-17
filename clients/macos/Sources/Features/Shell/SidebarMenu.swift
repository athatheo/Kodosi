import AppKit
import KodosiBridge
import KodosiDesign
import SwiftUI

struct SidebarMenu: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var open = false
    @State private var hovered = false
    @State private var signingOut = false
    let selected: Bool
    var wide = false
    var size: CGFloat = 34
    var alignment: HorizontalAlignment = .trailing

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.md, style: .continuous)
        let lit = hovered || open || selected
        Button { open.toggle() } label: {
            face(lit: lit)
                .background { BezelBackground(shape: shape, fill: theme.buttonFace(lit: lit), bezel: .quiet) }
                .contentShape(shape)
        }
        .buttonStyle(PressScaleStyle(scale: wide ? 0.97 : 0.95))
        .overlay(alignment: .topTrailing) {
            if !wide, !deps.people.incoming.isEmpty {
                CountBadge(count: deps.people.incoming.count).offset(x: 5, y: -5)
                    .allowsHitTesting(false)
                    .transition(AnyTransition.pop)
            }
        }
        .onHover { hovered = $0 }
        .animation(theme.motion.hover, value: lit)
        .animation(theme.motion.snappy, value: deps.people.incoming.count)
        .sidebarMenuTip(shown: !wide)
        .accessibilityLabel(Text("Menu"))
        .accessibilityIdentifier("sidebar.menu")
        .kodosiPopover(isPresented: $open, arrowEdge: .top, alignment: alignment) {
            SidebarMenuList { signingOut = true }
        }
        .confirmationDialog("Sign out?", isPresented: $signingOut, titleVisibility: .visible) {
            Button("Sign out", role: .destructive) { deps.account.signOut() }
        } message: {
            Text("Sharing ends. Sessions on this Mac keep running.")
        }
    }

    @ContentBuilder
    private func face(lit: Bool) -> some View {
        if wide {
            HStack(spacing: 7) {
                Image(icon: .appMenu).font(scaled: 13, weight: .bold)
                    .foregroundStyle(theme.colors.ink)
                Text("Menu")
                    .appTextStyle(.subhead).fontWeight(.semibold).lineLimit(1)
                    .foregroundStyle(theme.colors.ink)
                Spacer(minLength: 0)
                if !deps.people.incoming.isEmpty {
                    CountBadge(count: deps.people.incoming.count)
                        .transition(AnyTransition.pop)
                }
            }
            .padding(.horizontal, 14)
            .frame(maxWidth: .infinity).frame(height: size)
        } else {
            Image(icon: .appMenu).font(.system(size: size * 0.44, weight: .semibold))
                .foregroundStyle(lit ? theme.colors.ink : theme.colors.inkMuted)
                .frame(width: size, height: size)
        }
    }
}

private struct SidebarMenuList: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.closePanel) private var close
    @State private var usage = false
    let signOut: () -> Void

    private var takeoverSession: RuntimeSession? {
        func eligible(_ session: RuntimeSession) -> Bool {
            session.kind == .local && session.hasPrivateDesktop && !deps.canvas.watchingWindow(session)
        }
        if let selected = deps.workbench.selectedSessionId.flatMap(deps.session), eligible(selected) { return selected }
        return deps.dosi.canvases.first(where: eligible)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            PanelMenuRow(Text("Machines"), icon: .symbol(.machines), identifier: "sidebar.machines") {
                deps.workbench.showMachines()
            }
            .closesFlyout($usage)
            if let session = takeoverSession {
                TakeoverKey(DesktopTools(session, store: deps.canvas), inMenu: true)
                    .closesFlyout($usage)
            }
            if deps.notes.notebook != nil {
                PanelMenuRow(Text("Notes"), icon: .symbol(.notes), identifier: "sidebar.notes") {
                    deps.openNotes()
                }
                .closesFlyout($usage)
            }
            if !deps.launcher.usageAccounts.isEmpty {
                UsageMenuRow(launcher: deps.launcher, open: $usage)
                    .task(id: deps.launcher.usageSourceID) { await deps.launcher.refreshUsage() }
                    .kodosiFlyout(isPresented: usage) {
                        UsagePanel(launcher: deps.launcher, start: start)
                    }
                    .transition(.opacity)
            }
            PanelMenuRow(Text("Friends"), icon: .symbol(.friends), identifier: "header.people") {
                deps.workbench.section = .people
            } trailing: {
                if !deps.people.incoming.isEmpty {
                    CountBadge(count: deps.people.incoming.count)
                }
            }
            .closesFlyout($usage)
            PanelMenuRow(Text("Resume a conversation"), icon: .symbol(.history), identifier: "sidebar.resume") {
                deps.workbench.showsHistory = true
            }
            .closesFlyout($usage)
            PanelMenuDivider()
            PanelMenuRow(Text("Settings"), icon: .symbol(.settings), identifier: "header.settings") {
                deps.workbench.section = .settings
            }
            .closesFlyout($usage)
            PanelMenuRow(Text("About Kodosi"), icon: .symbol(.about), identifier: "sidebar.about") {
                NSApp.orderFrontStandardAboutPanel(nil)
            }
            .closesFlyout($usage)
            PanelMenuRow(Text(verbatim: deps.updater.actionTitle), icon: .symbol(.download), identifier: "sidebar.updates") {
                deps.updater.restart()
            }
            .disabled(!deps.updater.canAct)
            .closesFlyout($usage)
            if deps.account.userId != nil {
                PanelMenuDivider()
                PanelMenuRow(Text("Sign out…"), icon: .symbol(.leave), identifier: "sidebar.signOut",
                             action: signOut)
                    .closesFlyout($usage)
            }
        }
        .padding(6)
        .panelMenuWidth(224)
        .task { await deps.launcher.refresh() }
        .animation(theme.motion.fade, value: deps.launcher.usageAccounts.isEmpty)
    }

    private func start(_ info: AgentInfo, _ account: AgentAccount) {
        close()
        deps.workbench.launcherDraft.select(nil)
        if deps.settings.lastComputer != nil {
            deps.settings.lastComputer = nil
            deps.settings.save()
        }
        var pick = deps.launcher.choice.pick(info.agent)
        pick.account = account.name
        deps.launcher.choose(.tab(info.agent))
        deps.launcher.choose(.pick(pick))
        deps.openLauncher()
    }
}

private extension View {
    @ContentBuilder
    func sidebarMenuTip(shown: Bool) -> some View {
        if shown {
            tip("Menu")
        } else {
            self
        }
    }

    func closesFlyout(_ flyout: Binding<Bool>) -> some View {
        onHover { inside in
            if inside {
                flyout.wrappedValue = false
            }
        }
    }
}
