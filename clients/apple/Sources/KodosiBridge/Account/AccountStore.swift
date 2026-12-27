import Foundation
import Observation

@MainActor
@Observable
public final class AccountStore {
    /// The approval of another device by the code that it shows.
    public enum Approval: Equatable, Sendable {
        case checking(code: String)
        case confirming(String, code: String)
        case approving(String)
        case approved(String)
        case failed(String)

        public var isBusy: Bool {
            switch self {
            case .checking, .approving: true
            case .confirming, .approved, .failed: false
            }
        }
    }

    public enum Offer: Equatable, Sendable {
        case requesting(UUID)
        case shown(qr: [String])
        case approved(String)
        case ended
        case failed(String)
    }

    private struct DeviceList: Decodable {
        let devices: [MyDeviceEntry]
        let reset: DeviceReset?
    }

    public private(set) var userId: String?
    /// The sign-in of this device. Nothing here changes it but the runtime.
    public private(set) var state = AccountState()
    /// The runtime said how it is.
    public private(set) var heard = false
    public private(set) var devices: [MyDeviceEntry] = []
    public private(set) var deviceRequests: [DeviceLinkRequest] = []
    /// Another device that wants to start fresh.
    public private(set) var otherDeviceReset: DeviceReset?
    public private(set) var approval: Approval?
    public private(set) var offer: Offer?
    public private(set) var creatingRecoveryKey = false
    public private(set) var newRecoveryKey: String?
    public private(set) var online = true

    @ObservationIgnored private let commands: CommandSink
    @ObservationIgnored private let browser: String

    public init(commands: CommandSink, browser: String) {
        self.commands = commands
        self.browser = browser
    }

    public var isReady: Bool {
        state.step == .ready
    }

    /// Kodosi signs in by itself, or finishes what the person did on the page.
    public var signingIn: Bool {
        state.step == .restoring || state.step == .finishing
    }

    public var selfDeviceId: String? {
        state.deviceId
    }

    /// The page that signs the person in.
    public var signInPage: URL? {
        state.page.flatMap(ExternalAuthURL.parse)
    }

    /// The page where the person confirms that the account goes.
    public var deletionPage: URL? {
        state.deletion?.page.flatMap(ExternalAuthURL.parse)
    }

    public var selfName: String {
        let name = state.displayName?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return name.isEmpty ? String(localized: "You", bundle: .module) : name
    }

    public var hasRecoveryKey: Bool {
        devices.contains(where: \.recoveryKey)
    }

    /// The device that waits for the person to say yes.
    public var deviceToConfirm: String? {
        if case let .confirming(device, _) = approval { device } else { nil }
    }

    public var hasOtherDevices: Bool {
        devices.contains { $0.deviceId != selfDeviceId && !$0.recoveryKey }
    }

    public func receiveConnection(_ event: RuntimeEvent) throws {
        guard event.type == "connection.state" else { throw UntakenEvent() }
        online = try event.value("online", as: Bool.self)
    }

    public func retryConnection() {
        commands.perform("connection.retry")
    }

    public func canRemove(_ device: MyDeviceEntry) -> Bool {
        isReady && device.deviceId != selfDeviceId
    }

    public func deletionSummary(projects: [ProjectEntry], terminals: String) -> String {
        let owned = projects.filter { $0.ownerUserId == userId }.map(\.name)
        var parts = [String(localized: "Kodosi deletes your devices, friends and sharing. Your messages in other people’s projects are deleted. Shared tasks and repository links stay.", bundle: .module)]
        if !owned.isEmpty {
            parts.append(String(localized: "These projects close for everyone in them: \(owned.formatted(.list(type: .and))).", bundle: .module))
        }
        parts.append(String(localized: "Your notes stay on your devices. Kodosi deletes the copy on its server.", bundle: .module))
        parts.append(terminals)
        return parts.joined(separator: "\n\n")
    }

    /// A new runtime says where the sign-in is.
    public func forgetSignIn() {
        state = AccountState()
        heard = false
    }

    /// Forgets what belonged to the account before. Where the sign-in is comes whole with each event.
    public func reset(userId: String?) {
        self.userId = userId
        devices = []
        deviceRequests = []
        otherDeviceReset = nil
        approval = nil
        offer = nil
        creatingRecoveryKey = false
        newRecoveryKey = nil
        online = true
    }

    public func receiveAccount(_ event: RuntimeEvent) throws {
        guard event.type == "account.state" else { throw UntakenEvent() }
        state = try event.decoded()
        heard = true
    }

    public func receiveDevices(_ event: RuntimeEvent) throws {
        switch event.type {
        case "devices.list":
            let list = try event.decoded(as: DeviceList.self)
            (devices, otherDeviceReset) = (list.devices, list.reset)
        case "devices.link.snapshot":
            deviceRequests = try event.value("requests")
        case "devices.link.offerResolved":
            guard case .shown = offer else { break }
            if event.string("outcome") == "approved" {
                offer = .approved(event.string("deviceLabel") ?? "")
            } else {
                offer = event.string("message").map(Offer.failed) ?? .ended
            }
        default:
            throw UntakenEvent()
        }
    }

    private static func rows(of event: RuntimeEvent) -> [String] {
        (try? event.value("qr", as: [String].self)) ?? []
    }

    /// Asks for something that shows by the state of the sign-in, also when it does not work.
    private func go(_ type: String, _ fields: JSONValue = [:]) {
        commands.request(type, fields) { _ in }
    }

    public func signIn() {
        guard !state.isUnderWay, !isReady else { return }
        restartSignIn()
    }

    public func restartSignIn() {
        go("auth.login.start", ["browser": .string(browser), "language": .string(AppLanguage.current)])
    }

    public func finishSignIn(with answer: URL) {
        guard state.step == .browser else { return }
        go("auth.login.finish", ["url": .string(answer.absoluteString)])
    }

    public func cancelSignIn() {
        switch state.step {
        case .opening, .browser, .finishing: go("auth.login.cancel")
        default: break
        }
    }

    public func requestDeviceApproval() {
        go("devices.link.startSelf")
    }

    public func cancelDeviceApproval() {
        go("devices.link.cancelSelf")
    }

    @discardableResult
    public func joinDevice(scanned code: String) -> Bool {
        switch state.step {
        case .choosing, .showingCode:
            go("devices.link.startSelf", ["code": .string(code)])
            return true
        default:
            return false
        }
    }

    public func offerDevice() {
        let request = UUID()
        offer = .requesting(request)
        commands.request("devices.link.offer") { [weak self] result in
            guard let self, offer == .requesting(request) else { return }
            offer = switch result {
            case let .success(answer): .shown(qr: Self.rows(of: answer))
            case let .failure(error): .failed(error.localizedDescription)
            }
        }
    }

    public func endOffer() {
        switch offer {
        case .requesting, .shown: commands.perform("devices.link.offer.cancel")
        case .approved, .ended, .failed, nil: break
        }
        offer = nil
    }

    public func useRecoveryKey(_ key: String) {
        let key = key.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !key.isEmpty else { return }
        go("devices.recovery.use", ["key": .string(key)])
    }

    public func startFresh() {
        go("devices.reset")
    }

    /// Stops the new start of this device.
    public func stopReset() {
        if let reset = state.reset {
            go("devices.reset.cancel", ["resetId": .string(reset.resetId)])
        }
    }

    /// Stops the new start of another device.
    public func stopOtherReset() {
        if let reset = otherDeviceReset {
            commands.perform("devices.reset.cancel", ["resetId": .string(reset.resetId)])
        }
    }

    public func signOut() {
        commands.perform("auth.logout")
    }

    public func refreshDevices() async {
        _ = try? await commands.request("devices.refresh")
    }

    public func checkDevice(code: String) {
        let code = code.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !code.isEmpty, approval?.isBusy != true else { return }
        approval = .checking(code: code)
        commands.request("devices.link.check", ["code": .string(code)]) { [weak self] result in
            guard let self, approval == .checking(code: code) else { return }
            approval = switch result {
            case let .success(answer): .confirming(answer.string("deviceLabel") ?? "", code: code)
            case let .failure(error): .failed(error.localizedDescription)
            }
        }
    }

    public func confirmApproval() {
        guard case let .confirming(device, code) = approval else { return }
        approval = .approving(device)
        commands.request("devices.link.approve", ["code": .string(code)]) { [weak self] result in
            guard let self, approval == .approving(device) else { return }
            approval = switch result {
            case .success: .approved(device)
            case let .failure(error): .failed(error.localizedDescription)
            }
        }
    }

    public func finishApproval() {
        approval = nil
    }

    public func revokeDevice(_ device: MyDeviceEntry) {
        commands.perform("devices.revoke", ["deviceId": .string(device.deviceId)])
    }

    public func createRecoveryKey() {
        guard !creatingRecoveryKey else { return }
        creatingRecoveryKey = true
        commands.request("devices.recovery.create") { [weak self] result in
            guard let self, creatingRecoveryKey else { return }
            creatingRecoveryKey = false
            switch result {
            case let .success(answer): newRecoveryKey = answer.string("key")
            case let .failure(error): commands.report(error)
            }
        }
    }

    public func dismissRecoveryKey() {
        newRecoveryKey = nil
    }

    public func deleteAccount() {
        guard state.deletion == nil else { return }
        commands.perform("auth.deleteAccount")
    }

    public func cancelAccountDeletion() {
        commands.perform("auth.deleteAccount.cancel")
    }
}
