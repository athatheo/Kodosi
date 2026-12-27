use std::{ffi::c_void, sync::Arc};

use kodosi_runtime::{TalkInput, talk::Sound};

use super::{
    KODOSI_FFI_DESER_FAILED,
    callbacks::{CallbackScope, UserData},
    instance::with_instance,
    links::words,
};

pub const KODOSI_TALK_SOUND: i32 = 0;
pub const KODOSI_TALK_SENTENCE_END: i32 = 1;
pub const KODOSI_TALK_HUSH: i32 = 2;

/// The callback runs on two threads. Calls for the same wave cannot overlap.
type TalkSoundCb = Option<unsafe extern "C" fn(u64, i32, u64, *const f32, usize, *mut c_void)>;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_talk_play(
    handle: *mut c_void,
    callback: TalkSoundCb,
    userdata: *mut c_void,
) -> i32 {
    with_instance(handle, |instance| {
        let callback = callback.ok_or(KODOSI_FFI_DESER_FAILED)?;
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
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_talk_hear(
    handle: *mut c_void,
    samples: *const f32,
    count: usize,
) -> i32 {
    with_instance(handle, |instance| {
        if count == 0 {
            return Ok(());
        }
        if samples.is_null() {
            return Err(KODOSI_FFI_DESER_FAILED);
        }
        let samples = unsafe { std::slice::from_raw_parts(samples, count) };
        instance.link.talk_line().hear(samples);
        Ok(())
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
    with_instance(handle, |instance| {
        let (done, pending) =
            unsafe { (words(done, done_length)?, words(pending, pending_length)?) };
        instance.link.talk(TalkInput::Words {
            done: done.to_owned(),
            pending: pending.to_owned(),
            from,
            to,
            settled: settled != 0,
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_talk_sounded(
    handle: *mut c_void,
    sentence: u64,
    ended: i32,
) -> i32 {
    with_instance(handle, |instance| {
        instance.link.talk(TalkInput::Sounded {
            sentence,
            ended: ended != 0,
        })
    })
}
