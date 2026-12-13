#if os(iOS)
    @testable import KodosiBridge
    import Testing

    private final class Speaker: TalkSpeaker {
        func sound(_: UnsafeBufferPointer<Float>, of _: UInt64, wave _: UInt64) {}
        func ended(_: UInt64, wave _: UInt64) {}
        func hush(wave _: UInt64) {}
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
