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
    var size: CGFloat = 34
    var alignment: HorizontalAlignment = .trailing

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.md, style: .continuous)
        let lit = hovered || open || selected
        Button { open.toggle() } label: {
            Image(icon: .settings).font(.system(size: size * 0.4, weight: .semibold))
                .foregroundStyle(lit ? theme.colors.ink : theme.colors.inkMuted)
                .frame(width: size, height: size)
                .background { BezelBackground(shape: shape, fill: theme.buttonFace(lit: lit), bezel: .quiet) }
                .contentShape(shape)
        }
        .buttonStyle(PressScaleStyle())
        .overlay(alignment: .topTrailing) {
            if !deps.people.incoming.isEmpty {
                CountBadge(count: deps.people.incoming.count).offset(x: 5, y: -5)
                    .allowsHitTesting(false)
                    .transition(AnyTransition.pop)
            }
        }
        .onHover { hovered = $0 }
        .animation(theme.motion.hover, value: lit)
        .animation(theme.motion.snappy, value: deps.people.incoming.count)
        .tip("Settings and more")
        .accessibilityLabel(Text("Settings and more"))
        .accessibilityIdentifier("sidebar.menu")
        .kodosiPopover(isPresented: $open, arrowEdge: .top, alignment: alignment) {
            SidebarMenuList { signingOut = true }
        }
        .onChange(of: open) { _, open in
            guard open else { return }
            Task {
                await deps.launcher.refresh()
                await deps.launcher.refreshUsage()
            }
        }
        .confirmationDialog("Sign out?", isPresented: $signingOut, titleVisibility: .visible) {
            Button("Sign out", role: .destructive) { deps.account.signOut() }
        } message: {
            Text("Sharing ends. Sessions on this Mac keep running.")
        }
    }
}

private struct SidebarMenuList: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.closePanel) private var close
    @State private var usage = false
    let signOut: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            if deps.account.isReady {
                PanelMenuRow(Text("My notes"), icon: .symbol(.notes), identifier: "sidebar.notes") {
                    deps.notes.raise(.desk)
                } trailing: {
                    Text(verbatim: deps.settings.shortcuts.keys(for: .notes).first?.label ?? "")
                        .appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                }
                .closesFlyout($usage)
            }
            PanelMenuRow(Text("My machines"), icon: .symbol(.machines), identifier: "sidebar.machines") {
                deps.workbench.showMachines()
            }
            .closesFlyout($usage)
            PanelMenuRow(Text("Settings"), icon: .symbol(.settings), identifier: "header.settings") {
                deps.workbench.section = .settings
            } trailing: {
                Text(verbatim: deps.settings.shortcuts.keys(for: .settings).first?.label ?? "")
                    .appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
            }
            .closesFlyout($usage)
            PanelMenuRow(Text("Friends"), icon: .symbol(.friends), identifier: "header.people") {
                deps.workbench.section = .people
            } trailing: {
                if !deps.people.incoming.isEmpty {
                    CountBadge(count: deps.people.incoming.count)
                }
            }
            .closesFlyout($usage)
            if !deps.launcher.usageAccounts.isEmpty {
                UsageMenuRow(launcher: deps.launcher, open: $usage)
                    .kodosiFlyout(isPresented: usage) {
                        UsagePanel(launcher: deps.launcher, start: start)
                    }
                    .transition(.opacity)
            }
            PanelMenuRow(Text("Resume a conversation"), icon: .symbol(.history), identifier: "sidebar.resume") {
                deps.workbench.showsHistory = true
            }
            .closesFlyout($usage)
            PanelMenuDivider()
            PanelMenuRow(Text("About Kodosi"), icon: .symbol(.about), identifier: "sidebar.about") {
                NSApp.orderFrontStandardAboutPanel(nil)
            }
            .closesFlyout($usage)
            PanelMenuRow(Text("Check for Updates…"), icon: .symbol(.download), identifier: "sidebar.updates") {
                deps.updater.check()
            }
            .disabled(!deps.updater.started)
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
        .animation(theme.motion.fade, value: deps.launcher.usageAccounts.isEmpty)
    }

    private func start(_ info: AgentInfo, _ account: AgentAccount) {
        close()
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
    func closesFlyout(_ flyout: Binding<Bool>) -> some View {
        onHover { inside in
            if inside {
                flyout.wrappedValue = false
            }
        }
    }
}
