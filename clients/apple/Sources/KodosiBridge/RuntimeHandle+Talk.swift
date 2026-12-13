#if os(iOS)
    import Foundation
    import KodosiKit
    import os
    import Synchronization

    /// The runtime calls it from two of its threads, never at the same time for one wave.
    public protocol TalkSpeaker: AnyObject, Sendable {
        func sound(_ samples: UnsafeBufferPointer<Float>, of sentence: UInt64, wave: UInt64)
        func ended(_ sentence: UInt64, wave: UInt64)
        func hush(wave: UInt64)
    }

    final class TalkSpeakerSlot: Sendable {
        private let speaker = Mutex<any TalkSpeaker?>(nil)

        var current: any TalkSpeaker? {
            get { speaker.withLock { $0 } }
            set { speaker.withLock { $0 = newValue } }
        }
    }

    public extension RuntimeHandle {
        static let talkMicrophoneRate = Double(KODOSI_TALK_MICROPHONE_RATE)
        static let talkVoiceRate = Double(KODOSI_TALK_VOICE_RATE)

        @MainActor
        func talkPlay(through speaker: any TalkSpeaker) -> Bool {
            // The runtime calls only while it runs, and this object lives longer than its runtime.
            let userdata = Unmanaged.passUnretained(self).toOpaque()
            talkSpeaker.current = speaker
            let registered = talk("play") { kodosi_talk_play($0, Self.onTalkSound, userdata) }
            if !registered {
                talkSpeaker.current = nil
            }
            return registered
        }

        @MainActor
        func talkPlayEnded() {
            talkSpeaker.current = nil
        }

        func talkHear(_ samples: UnsafeBufferPointer<Float>) {
            guard let generation = currentGeneration() else { return }
            withHandle(matching: generation) { handle in
                var start = 0
                while start < samples.count {
                    let count = min(samples.count - start, Int(KODOSI_TALK_HEAR_MAX_SAMPLES))
                    _ = kodosi_talk_hear(handle, samples.baseAddress.map { $0 + start }, UInt(count))
                    start += count
                }
            }
        }

        func talkWords(done: String, pending: String, from: Double, to: Double, settled: Bool) {
            let done = Array(done.utf8)
            let pending = Array(pending.utf8)
            talk("words") { handle in
                done.withUnsafeBufferPointer { done in
                    pending.withUnsafeBufferPointer { pending in
                        kodosi_talk_words(
                            handle, done.baseAddress, UInt(done.count), pending.baseAddress, UInt(pending.count),
                            from, to, settled ? 1 : 0,
                        )
                    }
                }
            }
        }

        func talkSounded(_ sentence: UInt64, ended: Bool) {
            talk("sounded") { kodosi_talk_sounded($0, sentence, ended ? 1 : 0) }
        }

        @discardableResult
        private func talk(_ act: String, _ call: (UnsafeMutableRawPointer) -> Int32) -> Bool {
            guard let generation = currentGeneration() else { return false }
            let result = withHandle(matching: generation, call)
            if let result, result != Int32(KODOSI_FFI_OK) {
                Logger.runtime.error("talk \(act, privacy: .public) failed: \(result)")
            }
            return result == Int32(KODOSI_FFI_OK)
        }

        private static let onTalkSound: kodosi_talk_sound_cb_t = { wave, kind, sentence, samples, count, ud in
            autoreleasepool {
                guard let speaker = resolve(ud)?.talkSpeaker.current else { return }
                switch kind {
                case Int32(KODOSI_TALK_SOUND):
                    speaker.sound(UnsafeBufferPointer(start: samples, count: Int(count)), of: sentence, wave: wave)
                case Int32(KODOSI_TALK_SENTENCE_END):
                    speaker.ended(sentence, wave: wave)
                case Int32(KODOSI_TALK_HUSH):
                    speaker.hush(wave: wave)
                default:
                    break
                }
            }
        }
    }
#endif
