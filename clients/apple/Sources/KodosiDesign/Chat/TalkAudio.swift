import AVFoundation

#if os(iOS)
    @MainActor
    public struct TalkAudio: @unchecked Sendable {
        private let category: AVAudioSession.Category
        private let mode: AVAudioSession.Mode
        private let options: AVAudioSession.CategoryOptions
        private let hapticsWhileRecording: Bool
        private let quietAlerts: Bool

        public init() {
            let session = AVAudioSession.sharedInstance()
            category = session.category
            mode = session.mode
            options = session.categoryOptions
            hapticsWhileRecording = session.allowHapticsAndSystemSoundsDuringRecording
            quietAlerts = session.prefersNoInterruptionsFromSystemAlerts
        }

        public nonisolated func take(answering: Bool = false) throws {
            let session = AVAudioSession.sharedInstance()
            if answering {
                try session.setCategory(.playAndRecord, mode: .voiceChat, options: [.allowBluetoothHFP, .defaultToSpeaker])
            } else {
                try session.setCategory(.playAndRecord, mode: .default, options: [.allowBluetoothHFP, .bluetoothHighQualityRecording])
            }
            try session.setAllowHapticsAndSystemSoundsDuringRecording(true)
            try session.setPrefersNoInterruptionsFromSystemAlerts(true)
            try session.setActive(true)
        }

        public nonisolated func restore() {
            let session = AVAudioSession.sharedInstance()
            try? session.setActive(false, options: .notifyOthersOnDeactivation)
            try? session.setCategory(category, mode: mode, options: options)
            try? session.setAllowHapticsAndSystemSoundsDuringRecording(hapticsWhileRecording)
            try? session.setPrefersNoInterruptionsFromSystemAlerts(quietAlerts)
        }

        public func watch(ended: @escaping @MainActor (any Error?) -> Void) -> [any NSObjectProtocol] {
            let center = NotificationCenter.default
            return [
                center.addObserver(forName: AVAudioSession.interruptionNotification, object: nil, queue: .main) { note in
                    let began = (note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt) == AVAudioSession.InterruptionType.began.rawValue
                    MainActor.assumeIsolated {
                        if began {
                            ended(nil)
                        }
                    }
                },
                center.addObserver(forName: AVAudioSession.mediaServicesWereResetNotification, object: nil, queue: .main) { _ in
                    MainActor.assumeIsolated {
                        ended(nil)
                    }
                },
            ]
        }
    }
#else
    @MainActor
    struct TalkAudio: Sendable {
        nonisolated func take() throws {}

        nonisolated func restore() {}

        func watch(ended _: @escaping @MainActor (any Error?) -> Void) -> [any NSObjectProtocol] {
            []
        }
    }
#endif
