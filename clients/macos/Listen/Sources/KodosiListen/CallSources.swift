import AppKit
import CoreAudio

package struct ListenSource: Identifiable, Hashable, Sendable {
    package enum Kind: Hashable, Sendable {
        case app(bundleID: String)
        case everything
        case room
    }

    package let kind: Kind
    package let name: String
    package let bundle: URL?
    package let playing: Bool

    package var id: Kind {
        kind
    }

    package static let everything = ListenSource(kind: .everything, name: "", bundle: nil, playing: false)
    package static let room = ListenSource(kind: .room, name: "", bundle: nil, playing: false)

    package static func named(_ name: String, in apps: [ListenSource]) -> ListenSource? {
        switch name.lowercased() {
        case "room": return .room
        case "all": return .everything
        default:
            let matching = apps.filter { app in
                if case let .app(id) = app.kind, id == name { return true }
                return app.name.caseInsensitiveCompare(name) == .orderedSame
            }
            return matching.count == 1 ? matching.first : nil
        }
    }

    @MainActor
    package static func apps() -> [ListenSource] {
        let processes = AudioProcess.all()
        let own = NSRunningApplication.current
        return NSWorkspace.shared.runningApplications
            .filter { $0.activationPolicy == .regular && $0.processIdentifier != own.processIdentifier && $0.bundleIdentifier != own.bundleIdentifier }
            .compactMap { app -> ListenSource? in
                guard let bundleID = app.bundleIdentifier else { return nil }
                let mine = processes.filter { $0.belongs(to: app.processIdentifier, bundleID: bundleID) }
                guard !mine.isEmpty else { return nil }
                return ListenSource(
                    kind: .app(bundleID: bundleID), name: app.localizedName ?? bundleID, bundle: app.bundleURL,
                    playing: mine.contains(where: \.playing),
                )
            }
            .sorted { ($0.playing ? 0 : 1, $0.name.lowercased()) < ($1.playing ? 0 : 1, $1.name.lowercased()) }
    }
}

struct AudioProcess {
    let object: AudioObjectID
    let pid: pid_t
    let bundleID: String
    let playing: Bool

    func belongs(to app: pid_t, bundleID appBundle: String) -> Bool {
        pid == app || bundleID == appBundle || bundleID.hasPrefix(appBundle + ".")
    }

    static func all() -> [AudioProcess] {
        let objects: [AudioObjectID] = AudioObject.list(AudioObjectID(kAudioObjectSystemObject), kAudioHardwarePropertyProcessObjectList)
        return objects.compactMap { object in
            guard let pid: pid_t = AudioObject.value(object, kAudioProcessPropertyPID) else { return nil }
            let playing: UInt32 = AudioObject.value(object, kAudioProcessPropertyIsRunningOutput) ?? 0
            return AudioProcess(
                object: object, pid: pid, bundleID: AudioObject.string(object, kAudioProcessPropertyBundleID) ?? "",
                playing: playing != 0,
            )
        }
    }

    static func runningPIDs(of bundleID: String) -> [pid_t] {
        NSRunningApplication.runningApplications(withBundleIdentifier: bundleID).map(\.processIdentifier)
    }

    static func objects(of bundleID: String, runningPIDs apps: [pid_t]? = nil) -> [AudioObjectID] {
        let apps = apps ?? runningPIDs(of: bundleID)
        return all()
            .filter { process in
                process.bundleID == bundleID || process.bundleID.hasPrefix(bundleID + ".") || apps.contains(process.pid)
            }
            .map(\.object)
    }
}

enum AudioObject {
    static func address(_ selector: AudioObjectPropertySelector) -> AudioObjectPropertyAddress {
        AudioObjectPropertyAddress(
            mSelector: selector, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain,
        )
    }

    static func value<Value: BitwiseCopyable>(_ object: AudioObjectID, _ selector: AudioObjectPropertySelector) -> Value? {
        var address = address(selector)
        let wanted = MemoryLayout<Value>.size
        var size = UInt32(wanted)
        let value = UnsafeMutableRawPointer.allocate(byteCount: wanted, alignment: MemoryLayout<Value>.alignment)
        defer { value.deallocate() }
        value.initializeMemory(as: UInt8.self, repeating: 0, count: wanted)
        guard AudioObjectGetPropertyData(object, &address, 0, nil, &size, value) == noErr, size == wanted else { return nil }
        return value.load(as: Value.self)
    }

    static func string(_ object: AudioObjectID, _ selector: AudioObjectPropertySelector) -> String? {
        var address = address(selector)
        var size = UInt32(MemoryLayout<Unmanaged<CFString>?>.size)
        var value: Unmanaged<CFString>?
        guard AudioObjectGetPropertyData(object, &address, 0, nil, &size, &value) == noErr else { return nil }
        return value?.takeRetainedValue() as String?
    }

    static func list<Element>(_ object: AudioObjectID, _ selector: AudioObjectPropertySelector) -> [Element] {
        var address = address(selector)
        var size: UInt32 = 0
        guard AudioObjectGetPropertyDataSize(object, &address, 0, nil, &size) == noErr, size > 0 else { return [] }
        let count = Int(size) / MemoryLayout<Element>.stride
        return [Element](unsafeUninitializedCapacity: count) { buffer, filled in
            let status = AudioObjectGetPropertyData(object, &address, 0, nil, &size, buffer.baseAddress!)
            filled = status == noErr ? Int(size) / MemoryLayout<Element>.stride : 0
        }
    }
}
