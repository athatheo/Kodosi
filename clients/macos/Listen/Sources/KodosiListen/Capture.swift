import AVFoundation
import CoreAudio

/// Takes the sound of one app, or of all apps but Kodosi, as the macOS output plays it. macOS asks
/// the person for "System Audio Recording" the first time; the sound is never played anew.
final class CallTap: @unchecked Sendable {
    private let queue = DispatchQueue(label: "com.kodosi.listen.tap")
    private let description: CATapDescription
    private let bundleID: String?
    private var tap = AudioObjectID(kAudioObjectUnknown)
    private var device = AudioObjectID(kAudioObjectUnknown)
    private var proc: AudioDeviceIOProcID?
    private var refresh: any DispatchSourceTimer?

    init(source: ListenSource.Kind, batcher: SoundBatcher) throws {
        switch source {
        case let .app(bundleID):
            description = CATapDescription(monoMixdownOfProcesses: AudioProcess.objects(of: bundleID))
            self.bundleID = bundleID
        case .everything:
            let own = AudioObject.processObject(of: getpid()).map { [$0] } ?? []
            description = CATapDescription(monoGlobalTapButExcludeProcesses: own)
            bundleID = nil
        }
        description.uuid = UUID()
        description.name = "Kodosi"
        description.isPrivate = true
        description.muteBehavior = .unmuted
        try open(batcher)
    }

    private func open(_ batcher: SoundBatcher) throws {
        try check(AudioHardwareCreateProcessTap(description, &tap))
        guard var stream: AudioStreamBasicDescription = AudioObject.value(tap, kAudioTapPropertyFormat),
              let format = AVAudioFormat(streamDescription: &stream)
        else { throw ListenFailure.noSound(kAudioHardwareUnspecifiedError) }
        var aggregate: [String: Any] = [
            kAudioAggregateDeviceNameKey: "Kodosi",
            kAudioAggregateDeviceUIDKey: UUID().uuidString,
            kAudioAggregateDeviceIsPrivateKey: true,
            kAudioAggregateDeviceIsStackedKey: false,
            kAudioAggregateDeviceTapAutoStartKey: true,
            kAudioAggregateDeviceTapListKey: [[kAudioSubTapDriftCompensationKey: true, kAudioSubTapUIDKey: description.uuid.uuidString]],
        ]
        if let output = AudioObject.defaultOutputUID() {
            aggregate[kAudioAggregateDeviceMainSubDeviceKey] = output
            aggregate[kAudioAggregateDeviceSubDeviceListKey] = [[kAudioSubDeviceUIDKey: output]]
        }
        try check(AudioHardwareCreateAggregateDevice(aggregate as CFDictionary, &device))
        try check(AudioDeviceCreateIOProcIDWithBlock(&proc, device, queue) { _, input, time, _, _ in
            guard let buffer = AVAudioPCMBuffer(pcmFormat: format, bufferListNoCopy: input, deallocator: nil) else { return }
            let stamp = time.pointee
            batcher.take(buffer, at: stamp.mFlags.contains(.hostTimeValid) ? stamp.mHostTime : mach_absolute_time())
        })
        try check(AudioDeviceStart(device, proc))
        if let bundleID {
            refresh = Self.follow(bundleID, tap: tap, description: description, on: queue)
        }
    }

    /// An app can start a new program for its sound during a call, as a browser does. The timer
    /// does not keep the tap, so the tap never ends on the timer's queue.
    private static func follow(
        _ bundleID: String, tap: AudioObjectID, description: CATapDescription, on queue: DispatchQueue,
    ) -> any DispatchSourceTimer {
        var processes = Set(description.processes)
        let timer = DispatchSource.makeTimerSource(queue: queue)
        timer.schedule(deadline: .now() + 3, repeating: 3)
        timer.setEventHandler {
            let now = Set(AudioProcess.objects(of: bundleID))
            guard !now.isSubset(of: processes) else { return }
            processes.formUnion(now)
            description.processes = Array(processes)
            var address = AudioObject.address(kAudioTapPropertyDescription)
            var changed = Unmanaged.passUnretained(description).toOpaque()
            _ = AudioObjectSetPropertyData(tap, &address, 0, nil, UInt32(MemoryLayout<UnsafeMutableRawPointer>.size), &changed)
        }
        timer.resume()
        return timer
    }

    func stop() {
        if let refresh {
            refresh.cancel()
            queue.sync {}
        }
        refresh = nil
        if device != kAudioObjectUnknown {
            AudioDeviceStop(device, proc)
            if let proc {
                AudioDeviceDestroyIOProcID(device, proc)
            }
            AudioHardwareDestroyAggregateDevice(device)
            device = AudioObjectID(kAudioObjectUnknown)
        }
        if tap != kAudioObjectUnknown {
            AudioHardwareDestroyProcessTap(tap)
            tap = AudioObjectID(kAudioObjectUnknown)
        }
    }

    deinit {
        stop()
    }

    private func check(_ status: OSStatus) throws {
        guard status == noErr else {
            stop()
            throw ListenFailure.noSound(status)
        }
    }
}

/// The person's microphone, through the default input of this Mac.
@MainActor
final class Microphone {
    private let engine = AVAudioEngine()
    private let batcher: SoundBatcher
    private var observer: any NSObjectProtocol?

    init(batcher: SoundBatcher) {
        self.batcher = batcher
    }

    func start(ended: @escaping @MainActor (any Error) -> Void) throws {
        try tap()
        engine.prepare()
        try engine.start()
        observer = NotificationCenter.default.addObserver(
            forName: .AVAudioEngineConfigurationChange, object: engine, queue: .main,
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                do {
                    self.engine.stop()
                    self.engine.inputNode.removeTap(onBus: 0)
                    try self.tap()
                    try self.engine.start()
                } catch {
                    ended(error)
                }
            }
        }
    }

    private func tap() throws {
        let node = engine.inputNode
        let format = node.outputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0 else { throw ListenFailure.noMicrophone }
        let batcher = batcher
        node.installTap(onBus: 0, bufferSize: 4096, format: format) { buffer, time in
            batcher.take(buffer, at: time.isHostTimeValid ? time.hostTime : mach_absolute_time())
        }
    }

    func stop() {
        if let observer {
            NotificationCenter.default.removeObserver(observer)
        }
        observer = nil
        engine.stop()
        engine.inputNode.removeTap(onBus: 0)
    }
}

extension AudioObject {
    static func processObject(of pid: pid_t) -> AudioObjectID? {
        var address = address(kAudioHardwarePropertyTranslatePIDToProcessObject)
        var pid = pid
        var object = AudioObjectID(kAudioObjectUnknown)
        var size = UInt32(MemoryLayout<AudioObjectID>.size)
        let status = AudioObjectGetPropertyData(
            AudioObjectID(kAudioObjectSystemObject), &address, UInt32(MemoryLayout<pid_t>.size), &pid, &size, &object,
        )
        return status == noErr && object != kAudioObjectUnknown ? object : nil
    }

    static func defaultOutputUID() -> String? {
        guard let device: AudioDeviceID = value(AudioObjectID(kAudioObjectSystemObject), kAudioHardwarePropertyDefaultSystemOutputDevice),
              let uid: CFString = value(device, kAudioDevicePropertyDeviceUID)
        else { return nil }
        return uid as String
    }
}
