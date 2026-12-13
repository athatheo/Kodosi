#if os(iOS)
    @testable import KodosiBridge
    import Testing

    private final class Speaker: TalkSpeaker {
        func sound(_ samples: UnsafeBufferPointer<Float>, of sentence: UInt64, wave: UInt64) {}
        func ended(_ sentence: UInt64, wave: UInt64) {}
        func hush(wave: UInt64) {}
    }

    @Test @MainActor
    func `failed registration and shutdown release the speaker`() {
        let runtime = RuntimeHandle(inbox: RuntimeEventInbox())
        let speaker = Speaker()
        #expect(!runtime.talkPlay(through: speaker))
        #expect(runtime.talkSpeaker.current == nil)

        runtime.talkSpeaker.current = speaker
        runtime.stop()
        #expect(runtime.talkSpeaker.current == nil)
    }
#endif
