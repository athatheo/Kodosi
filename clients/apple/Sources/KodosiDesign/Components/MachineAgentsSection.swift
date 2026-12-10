import KodosiBridge
import SwiftUI

public struct MachineAgentsSection: View {
    @Environment(\.theme) private var theme
    public let launcher: LauncherState
    private let runInSession: (String) -> Void

    public init(launcher: LauncherState, runInSession: @escaping (String) -> Void) {
        self.launcher = launcher
        self.runInSession = runInSession
    }

    private var orderedAgents: [AgentInfo] {
        let all = launcher.allAgents
        let active = all.filter { $0.installed || launcher.task(for: $0.agent)?.status == .running }
        let missing = all.filter { !$0.installed && launcher.task(for: $0.agent)?.status != .running }
        return active + missing
    }

    private var failedTasks: [AgentTask] {
        orderedAgents.compactMap { info in
            guard let task = launcher.task(for: info.agent), task.status == .failed, task.message != nil else { return nil }
            return task
        }
    }

    public var body: some View {
        let agents = orderedAgents
        if !agents.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                header
                ListGroup {
                    ForEach(agents) { info in
                        row(info)
                    }
                }
                ForEach(failedTasks) { task in
                    if let message = task.message {
                        HStack(alignment: .center, spacing: 10) {
                            ErrorNote(message: message)
                            Button {
                                next(task)
                            } label: {
                                if task.command == nil {
                                    Text("Try again", bundle: .module)
                                } else {
                                    Text("Run in a session", bundle: .module)
                                }
                            }
                            .buttonStyle(.kodosi(.secondary, size: .small))
                            .fixedSize()
                            .accessibilityIdentifier("machines.agent.\(task.agent).retry")
                        }
                        .transition(AnyTransition.rise)
                    }
                }
            }
            .animation(theme.motion.fade, value: launcher.updates)
            .animation(theme.motion.fade, value: launcher.tasks)
            .animation(theme.motion.fade, value: launcher.checkingUpdates)
        }
    }

    private var header: some View {
        HStack(spacing: 8) {
            Text("Agents", bundle: .module)
                .appTextStyle(.subhead)
                .foregroundStyle(theme.colors.inkMuted)
                .padding(.leading, 4)
            Spacer(minLength: 8)
            if launcher.checkingUpdates {
                ProgressCaption(text: String(localized: "Checking…", bundle: .module))
                    .accessibilityIdentifier("machines.agents.checking")
            } else {
                Button {
                    Task { await launcher.checkUpdates(force: true) }
                } label: {
                    Text("Check for updates", bundle: .module)
                }
                .buttonStyle(.kodosi(.ghost, size: .small))
                .accessibilityIdentifier("machines.agents.checkUpdates")
            }
            if launcher.updatableAgents.count > 1 {
                Button {
                    Task { await launcher.updateAllAgents() }
                } label: {
                    Text("Update all", bundle: .module)
                }
                .buttonStyle(.kodosi(.primary, size: .small))
                .accessibilityIdentifier("machines.agents.updateAll")
            }
        }
        .frame(minHeight: 26)
    }

    private func row(_ info: AgentInfo) -> some View {
        let update = launcher.updateInfo(for: info.agent)
        let task = launcher.task(for: info.agent)
        let running = task?.status == .running
        let activity: AgentMark.Activity = running ? .working : info.installed ? .awake : .asleep
        let subtitle = subtitleText(info: info, update: update, task: task)
        let mono = info.installed && subtitle != nil
        return ListRow(
            title: info.kind.label,
            subtitle: subtitle,
            monoSubtitle: mono,
            titleColor: (info.installed || running) ? nil : theme.colors.inkMuted,
            leading: {
                AgentMark(kind: info.kind, size: 28, activity: activity)
            },
            trailing: {
                trailingControl(info: info, update: update, task: task)
            },
        )
        .frame(minHeight: 56)
        .accessibilityIdentifier("machines.agent.\(info.agent)")
    }

    private func subtitleText(info: AgentInfo, update: AgentUpdateInfo?, task: AgentTask?) -> String? {
        if task?.status == .running {
            if task?.kind == .update {
                if let installed = update?.installedVersion, let latest = update?.latestVersion, installed != latest {
                    return "\(installed) → \(latest)"
                }
                return update?.installedVersion
            }
            return nil
        }
        if info.installed {
            if update?.updateAvailable == true, let installed = update?.installedVersion, let latest = update?.latestVersion {
                return "\(installed) → \(latest)"
            }
            return update?.installedVersion
        }
        return String(localized: "Not installed", bundle: .module)
    }

    @ContentBuilder
    private func trailingControl(info: AgentInfo, update: AgentUpdateInfo?, task: AgentTask?) -> some View {
        if let task, task.status == .running {
            ProgressCaption(text: task.kind == .install
                ? String(localized: "Installing…", bundle: .module)
                : String(localized: "Updating…", bundle: .module))
                .accessibilityIdentifier("machines.agent.\(info.agent).busy")
        } else if info.installed {
            if update?.updateAvailable == true, update?.canUpdate == true {
                Button {
                    Task { await launcher.updateAgent(info.agent) }
                } label: {
                    Text("Update", bundle: .module)
                }
                .buttonStyle(.kodosi(.secondary, size: .small))
                .accessibilityIdentifier("machines.agent.\(info.agent).update")
            } else if launcher.updatesChecked, update?.updateAvailable == false,
                      update?.installedVersion != nil, update?.latestVersion != nil
            {
                StatusSign(form: .done)
                    .accessibilityLabel(Text("Up to date", bundle: .module))
                    .accessibilityIdentifier("machines.agent.\(info.agent).upToDate")
            } else if launcher.updatesChecked, update?.canUpdate == true {
                Button {
                    Task { await launcher.updateAgent(info.agent) }
                } label: {
                    Text("Update", bundle: .module)
                }
                .buttonStyle(.kodosi(.secondary, size: .small))
                .accessibilityIdentifier("machines.agent.\(info.agent).update")
            }
        } else {
            Button {
                Task { await launcher.installAgent(info.agent) }
            } label: {
                Text("Install", bundle: .module)
            }
            .buttonStyle(.kodosi(.secondary, size: .small))
            .accessibilityIdentifier("machines.agent.\(info.agent).install")
        }
    }

    private func next(_ task: AgentTask) {
        if let command = task.command {
            runInSession(command)
        } else {
            retry(task)
        }
    }

    private func retry(_ task: AgentTask) {
        Task {
            switch task.kind {
            case .install: await launcher.installAgent(task.agent)
            case .update: await launcher.updateAgent(task.agent)
            }
        }
    }
}
