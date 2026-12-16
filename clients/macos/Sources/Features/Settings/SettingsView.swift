import KodosiDesign
import SwiftUI

struct SettingsView: View {
    @Environment(AppDependencies.self) private var deps

    var body: some View {
        let workbench = deps.workbench
        GeometryReader { room in
            SteadyScrollView {
                VStack(alignment: .leading, spacing: 26) {
                    header
                    Group {
                        switch workbench.settingsSection {
                        case .agents: AgentSettingsView()
                        case .dosi: DosiSettingsView().id(deps.accountEpoch)
                        case .browser: BrowserSettingsView()
                        case .documents: DocumentSettingsView()
                        case .devices: DeviceSettingsView()
                        case .terminal: TerminalSettingsView()
                        case .general: GeneralSettingsView()
                        case .shortcuts: ShortcutSettingsView()
                        }
                    }
                    .id(workbench.settingsSection)
                }
                .padding(.horizontal, room.size.width < 480 ? 14 : 36)
                .padding(.top, 54).padding(.bottom, 90)
                .frame(maxWidth: 760, alignment: .leading).frame(maxWidth: .infinity)
            }
        }
    }

    private var header: some View {
        let workbench = deps.workbench
        let sections = WorkbenchState.SettingsSection.allCases
        let selection = sections.firstIndex(of: workbench.settingsSection) ?? 0
        let dock = SectionDock(
            items: sections.enumerated().map { index, section in
                DockItem(id: index, title: section.title, symbol: section.symbol, key: section.rawValue)
            },
            selection: selection,
            identifier: "settings",
        ) { workbench.settingsSection = sections[$0] }
        return ViewThatFits(in: .horizontal) {
            PageHeader(title: "Settings") { dock }
            VStack(alignment: .leading, spacing: 14) {
                PageHeader(title: "Settings") {}
                ScrollViewReader { reader in
                    SteadyScrollView(.horizontal) { dock }
                        .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
                        .onChange(of: selection, initial: true) { _, index in
                            reader.scrollTo(index, anchor: .center)
                        }
                }
                .fixedSize(horizontal: false, vertical: true)
            }
        }
    }
}

extension SegmentedPill {
    func fittingSettingsRow(_ title: LocalizedStringKey) -> some View {
        ViewThatFits(in: .horizontal) {
            fixedSize()
            MenuPicker(title: title, selection: $selection, values: options.map(\.value), label: { value in
                options.first { $0.value == value }?.title ?? ""
            }, identifier: identifier)
        }
    }
}

private extension WorkbenchState.SettingsSection {
    var title: String {
        switch self {
        case .terminal: String(localized: "Terminal")
        case .agents: String(localized: "Agents")
        case .dosi: String(localized: "Dosi")
        case .browser: String(localized: "Browser")
        case .documents: String(localized: "Documents")
        case .devices: String(localized: "Account")
        case .general: String(localized: "General")
        case .shortcuts: String(localized: "Shortcuts")
        }
    }

    var symbol: KodosiIcon {
        switch self {
        case .terminal: .terminal
        case .agents: .agents
        case .dosi: .dosi
        case .browser: .browserA
        case .documents: .liveDoc
        case .devices: .person
        case .general: .settings
        case .shortcuts: .command
        }
    }
}
