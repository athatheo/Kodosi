import KodosiApp
import KodosiBridge
import KodosiDesign
import SwiftUI

/// The computer that the session starts on.
struct LauncherComputerKey: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let new: NewSession
    @Binding var menu: LauncherMenu?
    var remember = true

    var body: some View {
        let computer = new.place?.computer
        LauncherKey(
            title: computer.map(deps.computerName) ?? String(localized: "This Mac"), boxed: true, maxWidth: 150, open: menu == .computer,
            identifier: "launcher.computer", label: String(localized: "Computer"),
        ) {
            Image(icon: .computer(computer == nil ? .mac : deps.power.system(of: computer)))
                .font(scaled: 11, weight: .semibold).foregroundStyle(theme.colors.inkMuted)
        } accessory: {} action: {
            $menu.toggle(.computer)
        }
        .kodosiPopover(isPresented: $menu.shows(.computer), alignment: .leading) {
            PickerList(rows: PickerRow.computers(deps, current: new.place) { new.choose($0, remember: remember); menu = nil },
                       identifier: "launcher.list.computer", width: 250, close: { menu = nil })
                .truncationMode(.middle)
        }
    }
}

/// The project that the session is for, with the people who can see it.
struct LauncherProjectKey: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let new: NewSession
    let members: [ProjectMemberEntry]
    /// So many tabs stand beside it.
    let tabs: Int
    @Binding var menu: LauncherMenu?

    var body: some View {
        Group {
            if let project = new.project {
                LauncherKey(
                    title: deps.projects.selectionLabel(project), boxed: true, maxWidth: tabs > 5 ? 68 : tabs > 4 ? 92 : 132,
                    open: menu == .project, identifier: "launcher.project", label: String(localized: "Project"),
                ) {
                    ProjectSigil(key: project, size: 15)
                } accessory: {
                    if !members.isEmpty {
                        AvatarStack(
                            people: members.map { AvatarStack.Person(id: $0.userId, name: $0.personName) },
                            size: 15, limit: tabs > 5 ? 1 : tabs > 4 ? 2 : 3, ring: theme.colors.band,
                        )
                    }
                } action: {
                    $menu.toggle(.project)
                }
            } else {
                IconButton(
                    title: "Put in a project", symbol: .projects, identifier: "launcher.project", size: 26,
                    open: menu == .project,
                ) {
                    $menu.toggle(.project)
                }
            }
        }
        .disabled(new.starting)
        .kodosiPopover(isPresented: $menu.shows(.project), alignment: .trailing) {
            PickerList(rows: PickerRow.projects(deps, current: new.project) { new.project = $0; menu = nil },
                       identifier: "launcher.list.project", width: 268, close: { menu = nil })
        }
    }
}
