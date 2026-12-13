import AVFAudio
import Foundation
import Synchronization

#if os(macOS)
    import CoreAudio
#endif

/// The video watch lends us one 10 ms stereo packet at a time. Bound
/// pending work and scheduled buffers together, including device startup.
final class BrowserSound: @unchecked Sendable {
    let stream: UInt32
    private let started: @Sendable () -> Void
    private let interrupted: @Sendable () -> Void
    private let stopped = Atomic(false)
    private let received = Atomic(false)

    var waiting: Bool {
        !received.load(ordering: .acquiring)
    }

    private let slots = DispatchSemaphore(value: 6)
    private let queue = DispatchQueue(label: "com.kodosi.browser.sound", qos: .userInitiated)

    // Only the serial queue touches the player, observers and idle deadline.
    private var output: Output?
    private var engineObserver: any NSObjectProtocol?
    #if os(macOS)
        private var route: AudioObjectPropertyListenerBlock?
    #elseif os(iOS)
        private var observers: [any NSObjectProtocol] = []
    #endif
    private var last = ContinuousClock.now

    init(stream: UInt32, started: @escaping @Sendable () -> Void = {}, interrupted: @escaping @Sendable () -> Void) {
        self.started = started
        self.stream = stream
        self.interrupted = interrupted
        queue.async { [self] in observeRoute() }
    }

    deinit {
        stopObservingRoute()
        close()
    }

    func receive(_ id: UInt32, _ samples: UnsafeBufferPointer<Int16>) {
        guard id == stream, samples.count == 960, !stopped.load(ordering: .acquiring),
              slots.wait(timeout: .now()) == .success else { return }
        if waiting, !received.exchange(true, ordering: .acquiringAndReleasing) {
            started()
        }
        let received = ContinuousClock.now
        let packet = Array(samples)
        queue.async { [self] in
            guard !stopped.load(ordering: .acquiring), received.duration(to: .now) < .milliseconds(60) else {
                slots.signal()
                return
            }
            if output == nil {
                guard let player = Output() else {
                    slots.signal()
                    interrupt()
                    return
                }
                output = player
                engineObserver = NotificationCenter.default.addObserver(forName: .AVAudioEngineConfigurationChange,
                                                                        object: player.engine, queue: nil)
                { [weak self] _ in
                    self?.interrupt()
                }
                checkIdle()
            }
            last = .now
            if stopped.load(ordering: .acquiring) || output?.schedule(packet, slots: slots) != true {
                slots.signal()
            }
        }
    }

    func stop() {
        if !stopped.exchange(true, ordering: .acquiringAndReleasing) {
            queue.async { [self] in
                close()
                stopObservingRoute()
            }
        }
    }

    private func interrupt() {
        guard !stopped.load(ordering: .acquiring) else { return }
        stop()
        interrupted()
    }

    /// Keep observing during silence. A video can resume long after the
    /// player was released, on speakers the listener never selected.
    private func observeRoute() {
        #if os(macOS)
            let changed: AudioObjectPropertyListenerBlock = { [weak self] _, _ in self?.interrupt() }
            var address = PropertyAddress(kAudioHardwarePropertyDefaultOutputDevice)
            guard AudioObjectAddPropertyListenerBlock(AudioObjectID(kAudioObjectSystemObject), &address, queue, changed) == noErr else {
                interrupt()
                return
            }
            route = changed
        #elseif os(iOS)
            let center = NotificationCenter.default
            for name in [AVAudioSession.interruptionNotification, AVAudioSession.mediaServicesWereResetNotification] {
                observers.append(center.addObserver(forName: name, object: nil, queue: nil) { [weak self] _ in
                    self?.interrupt()
                })
            }
            observers.append(center.addObserver(forName: AVAudioSession.routeChangeNotification, object: nil, queue: nil) { [weak self] note in
                if note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue {
                    self?.interrupt()
                }
            })
        #endif
    }

    private func stopObservingRoute() {
        #if os(macOS)
            if let route {
                var address = PropertyAddress(kAudioHardwarePropertyDefaultOutputDevice)
                AudioObjectRemovePropertyListenerBlock(AudioObjectID(kAudioObjectSystemObject), &address, queue, route)
                self.route = nil
            }
        #elseif os(iOS)
            for observer in observers {
                NotificationCenter.default.removeObserver(observer)
            }
            observers.removeAll()
        #endif
    }

    private func checkIdle() {
        queue.asyncAfter(deadline: .now() + 0.5) { [weak self] in
            guard let self, output != nil else { return }
            if last.duration(to: .now) >= .milliseconds(500) {
                close()
            } else {
                checkIdle()
            }
        }
    }

    private func close() {
        if let engineObserver {
            NotificationCenter.default.removeObserver(engineObserver)
            self.engineObserver = nil
        }
        output?.stop()
        output = nil
    }

    private final class Output {
        let engine = AVAudioEngine()
        private let node = AVAudioPlayerNode()
        private let format: AVAudioFormat
        private var primed = false
        #if os(iOS)
            private var audioBefore: (AVAudioSession.Category, AVAudioSession.Mode, AVAudioSession.CategoryOptions)?
        #endif

        init?() {
            guard let format = AVAudioFormat(standardFormatWithSampleRate: 48000, channels: 2) else { return nil }
            self.format = format
            #if os(iOS)
                // Never reconfigure an in-progress voice conversation.
                let session = AVAudioSession.sharedInstance()
                guard session.category != .playAndRecord, session.category != .record else { return nil }
                // The silent switch mutes the default category, and the
                // person asked to hear this.
                audioBefore = (session.category, session.mode, session.categoryOptions)
                try? session.setCategory(.playback, mode: .default)
                try? session.setActive(true)
            #endif
            let device = engine.outputNode.outputFormat(forBus: 0)
            guard device.channelCount > 0, device.sampleRate > 0 else {
                stop()
                return nil
            }
            engine.attach(node)
            engine.connect(node, to: engine.mainMixerNode, format: format)
            do {
                try engine.start()
            } catch {
                stop()
                return nil
            }
        }

        func schedule(_ packet: [Int16], slots: DispatchSemaphore) -> Bool {
            guard let buffer = BrowserSound.stereo(packet, format: format) else { return false }
            node.scheduleBuffer(buffer, completionCallbackType: .dataConsumed) { _ in slots.signal() }
            if primed, !node.isPlaying {
                node.play()
            }
            primed = true
            return true
        }

        func stop() {
            node.stop()
            engine.stop()
            #if os(iOS)
                // A voice conversation or the message reader may have taken
                // the session since. Only undo what `init` set.
                let session = AVAudioSession.sharedInstance()
                if let (category, mode, options) = audioBefore,
                   session.category == .playback, session.mode == .default, session.categoryOptions.isEmpty
                {
                    try? session.setActive(false, options: .notifyOthersOnDeactivation)
                    try? session.setCategory(category, mode: mode, options: options)
                }
                audioBefore = nil
            #endif
        }
    }

    static func stereo(_ packet: [Int16], format: AVAudioFormat) -> AVAudioPCMBuffer? {
        guard packet.count == 960, !format.isInterleaved, format.channelCount == 2,
              let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 480),
              let channels = buffer.floatChannelData else { return nil }
        buffer.frameLength = 480
        for frame in 0 ..< 480 {
            channels[0][frame] = Float(packet[2 * frame]) / 32768
            channels[1][frame] = Float(packet[2 * frame + 1]) / 32768
        }
        return buffer
    }
}
