import AVFoundation
import CoreAudio
import Synchronization

private final class TapRefresher: @unchecked Sendable {
    let stopped = Atomic<Bool>(false)
    private let bundleID: String
    private let tap: AudioObjectID
    private let description: CATapDescription
    private var processes: Set<AudioObjectID>

    init(bundleID: String, tap: AudioObjectID, description: CATapDescription) {
        self.bundleID = bundleID
        self.tap = tap
        self.description = description
        processes = Set(description.processes)
    }

    func update(runningPIDs pids: [pid_t]) {
        guard !stopped.load(ordering: .acquiring) else { return }
        let now = Set(AudioProcess.objects(of: bundleID, runningPIDs: pids))
        guard now != processes else { return }
        processes = now
        description.processes = Array(processes)
        var address = AudioObject.address(kAudioTapPropertyDescription)
        var changed = Unmanaged.passUnretained(description).toOpaque()
        _ = AudioObjectSetPropertyData(tap, &address, 0, nil, UInt32(MemoryLayout<UnsafeMutableRawPointer>.size), &changed)
    }
}

final class CallTap {
    /// Only the tap queue uses the format after registration. Callbacks must
    /// never hold the tap itself, whose teardown drains that same queue.
    private final class TapFormat: @unchecked Sendable {
        var value: AVAudioFormat

        init(_ format: AVAudioFormat) {
            value = format
        }
    }

    private let queue = DispatchQueue(label: "com.kodosi.listen.tap")
    private let refreshQueue = DispatchQueue(label: "com.kodosi.listen.tap.refresh")
    private var refresher: TapRefresher?
    private let description: CATapDescription
    private let bundleID: String?
    private var tap = AudioObjectID(kAudioObjectUnknown)
    private var device = AudioObjectID(kAudioObjectUnknown)
    private var proc: AudioDeviceIOProcID?
    private var formatListener: AudioObjectPropertyListenerBlock?
    private var aliveListener: AudioObjectPropertyListenerBlock?
    private var refresh: any DispatchSourceTimer?

    init(app bundleID: String?, batcher: SoundBatcher) throws {
        if let bundleID {
            description = CATapDescription(monoMixdownOfProcesses: AudioProcess.objects(of: bundleID))
        } else {
            let own = AudioObject.processObject(of: getpid()).map { [$0] } ?? []
            description = CATapDescription(monoGlobalTapButExcludeProcesses: own)
        }
        self.bundleID = bundleID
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
        let current = TapFormat(format)
        // The device holds only the tap. An output device in it would add its own input, such as a
        // headset's microphone, to the buffers, and would bind the tap to that device.
        let aggregate: [String: Any] = [
            kAudioAggregateDeviceNameKey: "Kodosi",
            kAudioAggregateDeviceUIDKey: UUID().uuidString,
            kAudioAggregateDeviceIsPrivateKey: true,
            kAudioAggregateDeviceIsStackedKey: false,
            kAudioAggregateDeviceTapAutoStartKey: true,
            kAudioAggregateDeviceTapListKey: [[kAudioSubTapDriftCompensationKey: true, kAudioSubTapUIDKey: description.uuid.uuidString]],
        ]
        try check(AudioHardwareCreateAggregateDevice(aggregate as CFDictionary, &device))
        let tapID = tap
        let update: AudioObjectPropertyListenerBlock = { _, _ in
            guard var updated: AudioStreamBasicDescription = AudioObject.value(tapID, kAudioTapPropertyFormat),
                  let next = AVAudioFormat(streamDescription: &updated)
            else { return }
            current.value = next
        }
        var formatAddress = AudioObject.address(kAudioTapPropertyFormat)
        if AudioObjectAddPropertyListenerBlock(tap, &formatAddress, queue, update) == noErr {
            formatListener = update
        }
        var aliveAddress = AudioObject.address(kAudioDevicePropertyDeviceIsAlive)
        if AudioObjectAddPropertyListenerBlock(device, &aliveAddress, queue, update) == noErr {
            aliveListener = update
        }
        try check(AudioDeviceCreateIOProcIDWithBlock(&proc, device, queue) { _, input, time, _, _ in
            guard let buffer = AVAudioPCMBuffer(pcmFormat: current.value, bufferListNoCopy: input, deallocator: nil)
            else { return }
            let stamp = time.pointee
            batcher.take(buffer, at: stamp.mFlags.contains(.hostTimeValid) ? stamp.mHostTime : mach_absolute_time())
        })
        try check(AudioDeviceStart(device, proc))
        if let bundleID {
            let refresher = TapRefresher(bundleID: bundleID, tap: tap, description: description)
            self.refresher = refresher
            refresh = Self.follow(bundleID, refresher: refresher, on: refreshQueue)
        }
    }

    /// The timer does not keep the tap, so the tap never ends on the timer's queue.
    private static func follow(
        _ bundleID: String, refresher: TapRefresher, on queue: DispatchQueue,
    ) -> any DispatchSourceTimer {
        let timer = DispatchSource.makeTimerSource(queue: .main)
        timer.schedule(deadline: .now() + 3, repeating: 3)
        timer.setEventHandler {
            let pids = AudioProcess.runningPIDs(of: bundleID)
            queue.async {
                refresher.update(runningPIDs: pids)
            }
        }
        timer.resume()
        return timer
    }

    func stop() {
        refresher?.stopped.store(true, ordering: .releasing)
        if let refresh {
            refresh.cancel()
            refreshQueue.sync {}
        }
        refresh = nil
        refresher = nil
        if let aliveListener, device != kAudioObjectUnknown {
            var address = AudioObject.address(kAudioDevicePropertyDeviceIsAlive)
            AudioObjectRemovePropertyListenerBlock(device, &address, queue, aliveListener)
            self.aliveListener = nil
        }
        if let formatListener, tap != kAudioObjectUnknown {
            var address = AudioObject.address(kAudioTapPropertyFormat)
            AudioObjectRemovePropertyListenerBlock(tap, &address, queue, formatListener)
            self.formatListener = nil
        }
        if device != kAudioObjectUnknown {
            AudioDeviceStop(device, proc)
            if let proc {
                AudioDeviceDestroyIOProcID(device, proc)
            }
            proc = nil
            AudioHardwareDestroyAggregateDevice(device)
            device = AudioObjectID(kAudioObjectUnknown)
        }
        queue.sync {}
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

@MainActor
final class Microphone {
    private let engine = AVAudioEngine()
    private let batcher: SoundBatcher
    private var observer: any NSObjectProtocol?
    private var stopped = false
    private var installed = false

    init(batcher: SoundBatcher) {
        self.batcher = batcher
    }

    func start(ended: @escaping @MainActor (any Error) -> Void) throws {
        try tap()
        engine.prepare()
        do {
            try engine.start()
        } catch {
            stop()
            throw error
        }
        observer = NotificationCenter.default.addObserver(
            forName: .AVAudioEngineConfigurationChange, object: engine, queue: .main,
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, !self.stopped else { return }
                do {
                    self.detach()
                    try self.tap()
                    try self.engine.start()
                } catch {
                    self.stop()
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
        let bufferSize = AVAudioFrameCount(max(format.sampleRate / 50, 256))
        // A tap with another format than its microphone ends the app, and the format read here can be the one
        // before a change of the audio device.
        node.installTap(onBus: 0, bufferSize: bufferSize, format: nil) { @Sendable buffer, time in
            batcher.take(buffer, at: time.isHostTimeValid ? time.hostTime : mach_absolute_time())
        }
        installed = true
    }

    private func detach() {
        guard installed else { return }
        installed = false
        engine.stop()
        engine.inputNode.removeTap(onBus: 0)
    }

    func stop() {
        guard !stopped else { return }
        stopped = true
        if let observer {
            NotificationCenter.default.removeObserver(observer)
        }
        observer = nil
        detach()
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
}
