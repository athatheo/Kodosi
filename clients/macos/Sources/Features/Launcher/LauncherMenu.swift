import Foundation
import KodosiBridge
import KodosiDesign

enum LauncherMenu: String, Equatable {
    case computer, folder, account, model, modes

    enum Pick: Equatable {
        case computer(String?), wake(String), folder(String), anotherFolder, account(String), newAccount, model(String?)
        case permissions(AgentPermissions), output(AgentOutput), chat(Bool)
    }

    static let terminal = "menu.terminal"
    static let chat = "menu.chat"
    static let add = "menu.add"
    static let choose = "menu.choose"
    static let standard = "menu.default"
    static let here = "menu.here"
    static let wake = "menu.wake."

    func pick(_ id: String) -> Pick {
        switch self {
        case .computer:
            if id.hasPrefix(Self.wake) {
                .wake(String(id.dropFirst(Self.wake.count)))
            } else {
                .computer(id == Self.here ? nil : id)
            }
        case .folder: id == Self.choose ? .anotherFolder : .folder(id)
        case .account: id == Self.add ? .newAccount : .account(id)
        case .model: .model(id == Self.standard ? nil : id)
        case .modes:
            if id == Self.terminal || id == Self.chat {
                .chat(id == Self.chat)
            } else {
                AgentOutput(rawValue: id).map(Pick.output) ?? .permissions(AgentPermissions(rawValue: id) ?? .ask)
            }
        }
    }

    func rows(_ plan: LaunchPlan, recents: [String], directory: String?, loading: Bool) -> [PickerRow] {
        switch self {
        case .computer:
            []
        case .folder:
            Self.folders(recents, current: directory)
        case .account:
            plan.info.map { Self.accounts($0, current: plan.account?.name ?? "", usage: { plan.usage(of: $0) }, loadsUsage: { plan.loadsUsage(of: $0) }) }
                ?? []
        case .model:
            Self.models(plan.models?.models, agent: plan.info?.kind.label ?? "", loading: loading, current: plan.modelId)
        case .modes:
            []
        }
    }

    static func computers(_ computers: [MyDeviceEntry], asleep: [MyDeviceEntry], power: [String: ComputerPower], current: String?,
                          labels: DeviceLabels) -> [PickerRow]
    {
        let here = String(localized: "This Mac")
        return [PickerRow(id: Self.here, title: here, icon: .device(.mac), current: current == nil)]
            + computers.map { PickerRow(id: $0.deviceId, title: labels.device($0), icon: .device(power[$0.deviceId]?.system), current: $0.deviceId == current) }
            + asleep.map { device in
                let waking = power[device.deviceId]?.busy == .waking
                let name = labels.device(device)
                return PickerRow(
                    id: Self.wake + device.deviceId, kind: waking ? .note : .action,
                    title: waking ? String(localized: "Waking \(name)…") : String(localized: "Wake \(name)"),
                    icon: .device(power[device.deviceId]?.system),
                )
            }
    }

    static func accounts(
        _ info: AgentInfo, current: String, usage: (AgentAccount) -> UsageLimit? = { _ in nil },
        loadsUsage: (AgentAccount) -> Bool = { _ in false },
    ) -> [PickerRow] {
        var rows = info.accounts.enumerated().map { place, account in
            let title = account.title(program: info.program)
            return PickerRow(
                id: account.name, title: title,
                subtitle: account.identity ?? String(localized: "Signs in when it starts"),
                icon: .account(
                    initial: String(title.prefix(1)), key: account.signIn, signedIn: account.identity != nil,
                    tint: info.kind.tint(account: place),
                ),
                usage: usage(account),
                loadsUsage: loadsUsage(account),
                current: account.name == current,
            )
        }
        if info.addsAccounts {
            rows.append(PickerRow(
                id: add, kind: .action, title: String(localized: "Add an account"),
                subtitle: String(localized: "Another subscription with its own sign-in"), icon: .slot(.add),
            ))
        }
        return rows
    }

    static func models(_ models: [AgentModel]?, agent: String, loading: Bool, current: String?) -> [PickerRow] {
        var rows = [PickerRow(id: standard, title: String(localized: "Default"), current: current == nil)]
        if models == nil {
            rows.append(PickerRow(
                id: "menu.models", kind: .note,
                title: loading ? String(localized: "Asking \(agent) for its models") : String(localized: "\(agent) lists no models"),
            ))
        }
        rows += (models ?? []).map { model in
            PickerRow(
                id: model.id, title: model.label,
                subtitle: model.label.caseInsensitiveCompare(model.id) == .orderedSame ? nil : model.id,
                current: model.id == current,
            )
        }
        return rows
    }

    static func folders(_ recents: [String], current: String?) -> [PickerRow] {
        recents.map { PickerRow(id: $0, title: folderName($0), subtitle: tilde($0), icon: .folder, current: $0 == current) }
            + [PickerRow(id: choose, kind: .action, title: String(localized: "Choose a folder…"), icon: .slot(.folder))]
    }
}

func recentFolders(_ deps: AppDependencies, chosen: String?, saved: [String]) -> [String] {
    let home = deps.storageBootstrap.defaultWorkingDirectory?.path
    var seen = Set([home].compactMap(\.self))
    let local: [String?] = deps.sessions.filter { $0.kind == .local }.map(\.localDirectory)
    let candidates: [String?] = [chosen, deps.settings.lastWorkingDir] + saved + local
    return Array(candidates.compactMap(\.self).filter { seen.insert($0).inserted }.prefix(7)) + [home].compactMap(\.self)
}

func folderName(_ path: String) -> String {
    tilde(path) == "~" ? "~" : HostPath.folderName(path)
}

func tilde(_ path: String) -> String {
    let home = ProcessInfo.processInfo.environment["HOME"] ?? FileManager.default.homeDirectoryForCurrentUser.path
    return path == home ? "~" : path.hasPrefix(home + "/") ? "~" + path.dropFirst(home.count) : path
}
