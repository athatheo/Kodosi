import Foundation
import Observation

public enum KeepAwake: String, CaseIterable, Decodable, Sendable {
    case agents
    case always
    case never
}

public struct ComputerPower: Decodable, Equatable, Sendable {
    public enum Busy: String, Decodable, Sendable {
        case waking
        case testing
    }

    public enum System: String, Decodable, Sendable {
        case mac
        case windows
        case linux

        public var name: String {
            switch self {
            case .mac: "Mac"
            case .windows: "Windows"
            case .linux: "Linux"
            }
        }
    }

    public enum Wakes: String, Decodable, Sendable {
        case tested
        case untested
        case blocked
    }

    public enum Away: String, Decodable, Sendable {
        case asleep
        case offline

        public var label: String {
            switch self {
            case .asleep: String(localized: "Asleep", bundle: .module)
            case .offline: String(localized: "Offline", bundle: .module)
            }
        }
    }

    public let deviceId: String
    public let system: System
    public let away: Away?
    public let wakes: Wakes?
    public let note: String?
    public let problem: String?
    public let sleepWarning: String?
    public let canWake: Bool
    public let canTest: Bool
    public let busy: Busy?
    public let keepAwake: KeepAwake
    /// This device could not send the wake signal, as it may not use the local network.
    public let localNetworkRefused: Bool?

    public var kind: String {
        [system.name, away?.label].compactMap(\.self).joined(separator: " · ")
    }
}

@MainActor
@Observable
public final class PowerStore {
    public private(set) var keepsAwake: KeepAwake?
    public private(set) var computers: [String: ComputerPower] = [:]
    @ObservationIgnored private let commands: CommandSink

    public init(commands: CommandSink) {
        self.commands = commands
    }

    public func receive(_ event: RuntimeEvent) throws {
        if event.type == "power.state" {
            keepsAwake = try event.payload["keepAwake"].map { try $0.decode(as: KeepAwake.self) }
            let listed = try event.value("computers", as: [ComputerPower].self)
            computers = Dictionary(listed.map { ($0.deviceId, $0) }) { _, later in later }
        }
    }

    public func system(of deviceId: String?) -> ComputerPower.System? {
        deviceId.flatMap { computers[$0]?.system }
    }

    public func asleep(among devices: [MyDeviceEntry]) -> [MyDeviceEntry] {
        devices.filter { computers[$0.deviceId]?.away == .asleep }
            .sorted { $0.label.localizedStandardCompare($1.label) == .orderedAscending }
    }

    public func computers(of account: AccountStore) -> [MyDeviceEntry] {
        let own = keepsAwake == nil ? [] : account.devices.filter { $0.deviceId == account.selfDeviceId }
        let others = account.devices.filter { device in
            device.deviceId != account.selfDeviceId && !device.recoveryKey
                && (account.onlineHosts.contains(device.deviceId) || computers[device.deviceId] != nil)
        }
        return own + others.sorted { $0.label.localizedStandardCompare($1.label) == .orderedAscending }
    }

    public func keepAwake(_ choice: KeepAwake) {
        commands.perform("power.keepAwake", ["keepAwake": .string(choice.rawValue)])
    }

    public func keepAwake(_ choice: KeepAwake, on computer: String) {
        commands.perform("power.keepAwake", ["keepAwake": .string(choice.rawValue), "computer": .string(computer)])
    }

    public func readyForSleep(_ id: String, account: AccountStore) -> ComputerPower? {
        guard account.online, account.localDeviceEnrolled, account.selfDeviceId != id, account.onlineHosts.contains(id),
              let power = computers[id], power.away == nil, power.busy == nil, !power.canWake else { return nil }
        return power
    }

    public func sleep(_ confirmed: ComputerPower) {
        guard computers[confirmed.deviceId] == confirmed, confirmed.away == nil, confirmed.busy == nil else { return }
        commands.perform("power.sleep", ["computer": .string(confirmed.deviceId)])
    }

    public func wake(_ deviceId: String) {
        commands.perform("power.wake", ["deviceId": .string(deviceId)])
    }

    public func testWake(_ confirmed: ComputerPower) {
        guard computers[confirmed.deviceId] == confirmed, confirmed.canTest else { return }
        commands.perform("power.test", ["deviceId": .string(confirmed.deviceId)])
    }
}
