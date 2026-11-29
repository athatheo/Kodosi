import Foundation
import Observation

/// When a computer holds off the sleep that starts by itself.
public enum KeepAwake: String, CaseIterable, Decodable, Sendable {
    /// While an agent works on it, and for a few minutes after.
    case agents
    case always
    case never
}

/// How one computer of the person wakes, as the runtime knows it now.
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

    /// What the runtime knows about a wake of the computer from sleep.
    public enum Wakes: String, Decodable, Sendable {
        case tested
        case untested
        /// It does not wake until the person does what the note names.
        case blocked
    }

    public let deviceId: String
    public let system: System
    public let wakes: Wakes?
    /// What the person can expect of a wake, or the one setting to change for it.
    public let note: String?
    /// Why the computer does not wake now, with the one thing to do.
    public let problem: String?
    /// Why Kodosi may not wake the computer after it goes to sleep.
    public let sleepWarning: String?
    public let canWake: Bool
    public let canTest: Bool
    public let busy: Busy?
    public let keepAwake: KeepAwake

    /// The computer is offline, and a wake can reach it now or is on its way.
    public var asleep: Bool {
        canWake || busy == .waking
    }

    /// The state of the wake when there is something to show for it: a result, or a test to start.
    public var shownWake: Wakes? {
        wakes.flatMap { $0 == .untested && !canTest ? nil : $0 }
    }

    /// What the computer is and that it sleeps or is offline, as the few words under its name.
    public func kind(online: Bool) -> String {
        let state: String? = online ? nil
            : asleep ? String(localized: "Asleep", bundle: .module) : String(localized: "Offline", bundle: .module)
        return [system.name, state].compactMap(\.self).joined(separator: " · ")
    }
}

@MainActor
@Observable
public final class PowerStore {
    /// `nil` on a device that hosts no terminals.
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

    /// The computers that sleep and that a wake can reach now, and the ones that wake now.
    public func asleep(among devices: [MyDeviceEntry]) -> [MyDeviceEntry] {
        devices.filter { computers[$0.deviceId]?.asleep == true }
            .sorted { $0.label.localizedStandardCompare($1.label) == .orderedAscending }
    }

    /// This computer first, when it hosts terminals, then each other computer of the person that
    /// is online or that said how it wakes.
    public func computers(of account: AccountStore) -> [MyDeviceEntry] {
        let own = keepsAwake == nil ? [] : account.devices.filter { $0.deviceId == account.selfDeviceId }
        let others = account.devices.filter { device in
            device.deviceId != account.selfDeviceId && !device.recoveryKey
                && (account.onlineHosts.contains(device.deviceId) || computers[device.deviceId] != nil)
        }
        return own + others.sorted { $0.label.localizedStandardCompare($1.label) == .orderedAscending }
    }

    public func keepAwake(_ choice: KeepAwake) {
        keepsAwake = choice
        commands.perform("power.keepAwake", ["keepAwake": .string(choice.rawValue)])
    }

    public func keepAwake(_ choice: KeepAwake, on computer: String) {
        commands.perform("power.keepAwake", ["keepAwake": .string(choice.rawValue), "computer": .string(computer)])
    }

    public func sleep(_ computer: MyDeviceEntry) {
        commands.perform("power.sleep", ["computer": .string(computer.deviceId)])
    }

    public func wake(_ deviceId: String) {
        commands.perform("power.wake", ["deviceId": .string(deviceId)])
    }

    public func testWake(_ computer: MyDeviceEntry) {
        commands.perform("power.test", ["deviceId": .string(computer.deviceId)])
    }
}
