use kodosi_runtime::{TalkInput, talk::Sound};

use super::{
    Arc, CallbackScope, KODOSI_FFI_DESER_FAILED, KODOSI_FFI_NULL_HANDLE, KODOSI_FFI_OK,
    KODOSI_FFI_PAYLOAD_TOO_LARGE, UserData, c_void, caught, code, instance, payload,
};

pub const KODOSI_TALK_MICROPHONE_RATE: u32 = 16_000;
pub const KODOSI_TALK_VOICE_RATE: u32 = 24_000;
pub const KODOSI_TALK_SOUND: i32 = 0;
pub const KODOSI_TALK_SENTENCE_END: i32 = 1;
pub const KODOSI_TALK_HUSH: i32 = 2;
pub const KODOSI_TALK_HEAR_MAX_SAMPLES: usize = 16_000;

const _: () = assert!(KODOSI_TALK_VOICE_RATE == kodosi_runtime::talk::RATE);

/// The callback runs on two threads, never at the same time for one wave.
type TalkSoundCb = Option<unsafe extern "C" fn(u64, i32, u64, *const f32, usize, *mut c_void)>;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_talk_play(
    handle: *mut c_void,
    callback: TalkSoundCb,
    userdata: *mut c_void,
) -> i32 {
    caught(|| {
        let Some(instance) = instance(handle) else {
            return KODOSI_FFI_NULL_HANDLE;
        };
        let Some(callback) = callback else {
            return KODOSI_FFI_DESER_FAILED;
        };
        let state = Arc::clone(&instance.state);
        let userdata = UserData(userdata);
        instance
            .link
            .talk_line()
            .play_through(Arc::new(move |wave, sound| {
                let Some(_permit) = state.gate.enter() else {
                    return;
                };
                let _scope = CallbackScope::enter(&state.gate);
                let (kind, sentence, samples): (_, _, &[f32]) = match sound {
                    Sound::Part { sentence, samples } => (KODOSI_TALK_SOUND, sentence, samples),
                    Sound::End { sentence } => (KODOSI_TALK_SENTENCE_END, sentence, &[]),
                    Sound::Hush => (KODOSI_TALK_HUSH, 0, &[]),
                };
                unsafe {
                    callback(
                        wave,
                        kind,
                        sentence,
                        samples.as_ptr(),
                        samples.len(),
                        userdata.get(),
                    );
                }
            }));
        KODOSI_FFI_OK
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_talk_hear(
    handle: *mut c_void,
    samples: *const f32,
    count: usize,
) -> i32 {
    caught(|| {
        let Some(instance) = instance(handle) else {
            return KODOSI_FFI_NULL_HANDLE;
        };
        if count > KODOSI_TALK_HEAR_MAX_SAMPLES {
            return KODOSI_FFI_PAYLOAD_TOO_LARGE;
        }
        if samples.is_null() {
            return if count == 0 {
                KODOSI_FFI_OK
            } else {
                KODOSI_FFI_DESER_FAILED
            };
        }
        let samples = unsafe { std::slice::from_raw_parts(samples, count) };
        instance.link.talk_line().hear(samples);
        KODOSI_FFI_OK
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_talk_words(
    handle: *mut c_void,
    done: *const u8,
    done_length: usize,
    pending: *const u8,
    pending_length: usize,
    from: f64,
    to: f64,
    settled: i32,
) -> i32 {
    caught(|| {
        let Some(instance) = instance(handle) else {
            return KODOSI_FFI_NULL_HANDLE;
        };
        let words = |bytes, length| {
            let bytes = unsafe { payload(bytes, length) }?;
            std::str::from_utf8(bytes)
                .map(str::to_owned)
                .map_err(|_| KODOSI_FFI_DESER_FAILED)
        };
        let (done, pending) = match (words(done, done_length), words(pending, pending_length)) {
            (Ok(done), Ok(pending)) => (done, pending),
            (Err(code), _) | (_, Err(code)) => return code,
        };
        let input = TalkInput::Words {
            done,
            pending,
            from,
            to,
            settled: settled != 0,
        };
        instance
            .link
            .talk(input)
            .map_or_else(|error| code(&error), |()| KODOSI_FFI_OK)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_talk_sounded(
    handle: *mut c_void,
    sentence: u64,
    ended: i32,
) -> i32 {
    caught(|| {
        let Some(instance) = instance(handle) else {
            return KODOSI_FFI_NULL_HANDLE;
        };
        let input = TalkInput::Sounded {
            sentence,
            ended: ended != 0,
        };
        instance
            .link
            .talk(input)
            .map_or_else(|error| code(&error), |()| KODOSI_FFI_OK)
    })
}
