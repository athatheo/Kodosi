import Foundation

/// The sign-in of this device, as the runtime says it. The apps draw it and keep none of it.
public struct AccountState: Decodable, Equatable, Sendable {
    public enum Step: String, Decodable, Sendable {
        case restoring, signedOut, opening, browser, finishing
        case choosing, asking, showingCode, joining, recovering, startingFresh, waiting
        case ready
    }

    /// Where this device keeps its sign-in.
    public enum CredentialStore: String, Decodable, Sendable { case keychain, protectedFile, privateFile }

    public struct Deletion: Decodable, Equatable, Sendable {
        /// The page where the person confirms it.
        public let page: String?
    }

    public private(set) var step = Step.restoring
    /// How much of the sign-in is behind the person, of three parts.
    public private(set) var done = 0
    /// What went wrong, or what Kodosi waits for.
    public private(set) var message: String?
    public private(set) var displayName: String?
    public private(set) var reportServer: String?
    public private(set) var deviceId: String?
    public private(set) var page: String?
    public private(set) var code: String?
    public private(set) var qr: [String]?
    /// The new start that this device waits for.
    public private(set) var reset: DeviceReset?
    public private(set) var deletion: Deletion?
    public private(set) var credentialStore: CredentialStore?
    public private(set) var credentialFolder: String?

    public init() {}

    /// The person is on the way in and can go on with it.
    public var isUnderWay: Bool {
        switch step {
        case .opening, .browser, .finishing: true
        case .restoring, .signedOut, .ready: false
        default: isUntrusted
        }
    }

    /// Somebody is signed in, but no device of theirs trusts this one yet.
    public var isUntrusted: Bool {
        switch step {
        case .choosing, .asking, .showingCode, .joining, .recovering, .startingFresh, .waiting: true
        case .restoring, .signedOut, .opening, .browser, .finishing, .ready: false
        }
    }
}
