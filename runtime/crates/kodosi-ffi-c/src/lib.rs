use std::{
    ffi::{CStr, OsString, c_char, c_void},
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
    sync::{Arc, Mutex},
    time::Duration,
};

use kodosi_runtime::{
    CommandEnvelope, Error, EventBody, HostKind, dosi, files, protocol, speech, terminal, text,
};
use serde_json::{Value, json};

#[cfg(target_os = "android")]
mod android;
mod app;
mod callbacks;
mod canvas;
mod draft;
mod events;
#[cfg_attr(feature = "host", path = "host.rs")]
#[cfg_attr(feature = "phone", path = "phone.rs")]
mod here;
mod instance;
#[cfg_attr(feature = "host", path = "host_link.rs")]
#[cfg_attr(feature = "phone", path = "phone_link.rs")]
mod link;
mod links;
mod pending;
mod picture;
mod prose;
mod stage;
#[cfg(feature = "phone")]
mod talk;
mod terminal_bridge;
mod terminal_look;
#[cfg(feature = "host")]
mod typing;
mod video;
mod views;

pub use app::{kodosi_close_app, kodosi_forward_activation, kodosi_log, kodosi_prepare};
pub use events::kodosi_next_event;
pub use instance::kodosi_start;

use callbacks::{CallbackScope, lock};
use instance::{
    Done, Instance, caught, code_words, done, id, payload, payload_up_to, with_instance,
};
#[cfg(feature = "phone")]
pub use talk::*;
pub use terminal_bridge::*;
pub use terminal_look::*;
pub use video::{kodosi_video_restart, kodosi_video_unwatch, kodosi_video_watch};

pub const KODOSI_FFI_ABI_VERSION: u32 = 22;
pub const KODOSI_PROTOCOL_VERSION: u32 = 176;
pub const KODOSI_TERMINAL_IMAGE_STORAGE_MAX_BYTES: u64 = 67_108_864;
pub const KODOSI_FFI_OK: i32 = 0;
pub const KODOSI_FFI_NULL_HANDLE: i32 = 2;
pub const KODOSI_FFI_DESER_FAILED: i32 = 3;
pub const KODOSI_FFI_PAYLOAD_TOO_LARGE: i32 = 4;
pub const KODOSI_FFI_RUNTIME_STOPPED: i32 = 5;
pub const KODOSI_FFI_BUSY: i32 = 6;
pub const KODOSI_FFI_SESSION_NOT_FOUND: i32 = 7;
pub const KODOSI_FFI_STALE: i32 = 8;
pub const KODOSI_FFI_TERMINAL_CHECKPOINT_REJECTED: i32 = 9;
pub const KODOSI_FFI_PLATFORM_FAILED: i32 = 10;
pub const KODOSI_FFI_PANIC: i32 = -1;
pub const KODOSI_START_INVALID_CALLBACKS: i32 = 1;
pub const KODOSI_START_ALREADY_ACTIVE: i32 = 2;
pub const KODOSI_START_HOST_OUTDATED: i32 = 3;
pub const KODOSI_START_REJECTED: i32 = 4;
pub const KODOSI_START_FAILED: i32 = 5;
pub const KODOSI_START_FAILURE_MESSAGE_BYTES: usize = 512;
pub const KODOSI_FAILURE_WORDS_BYTES: usize = 256;
pub const KODOSI_HOST_KIND_UNKNOWN: i32 = 0;
pub const KODOSI_HOST_KIND_FOREGROUND: i32 = 1;
pub const KODOSI_HOST_KIND_BACKGROUND: i32 = 2;
pub const KODOSI_HOST_STOP_ACCEPTED: i32 = 0;
pub const KODOSI_HOST_STOP_REFUSED: i32 = 1;
pub const KODOSI_HOST_STOP_UNREACHABLE: i32 = 2;
pub const KODOSI_HOST_STOP_FAILED: i32 = 3;
pub const KODOSI_CLI_NOT_INVOKED: i32 = -1;
pub const KODOSI_APP_OWNER: i32 = 0;
pub const KODOSI_APP_SECONDARY: i32 = 1;
pub const KODOSI_APP_FORWARDED: i32 = 2;
pub const KODOSI_APP_FAILED: i32 = 3;
pub const KODOSI_LOG_INFO: i32 = 0;
pub const KODOSI_LOG_WARNING: i32 = 1;
pub const KODOSI_LOG_ERROR: i32 = 2;
pub const KODOSI_SCANNED_NOTHING: i32 = 0;
/// A friend invites the person.
pub const KODOSI_SCANNED_INVITE: i32 = 1;
/// A trusted device lets this one join it.
pub const KODOSI_SCANNED_JOIN: i32 = 2;
/// A new device waits for this one to approve it.
pub const KODOSI_SCANNED_APPROVE: i32 = 3;
pub const KODOSI_VIDEO_TAKEN: i32 = 0;
pub const KODOSI_VIDEO_FAILED: i32 = 1;
pub const KODOSI_VIDEO_H264: u8 = 0;
pub const KODOSI_VIDEO_HEVC: u8 = 1;
pub const KODOSI_VIDEO_DELTA: u8 = 0;
pub const KODOSI_VIDEO_KEY: u8 = 1;
pub const KODOSI_VIDEO_ANCHOR: u8 = 2;
/// An area gets exact pixels over the video.
pub const KODOSI_DETAIL_EXACT: u8 = 0;
/// The places show the video again.
pub const KODOSI_DETAIL_CLEAR: u8 = 1;
/// The whole picture shows the video again.
pub const KODOSI_DETAIL_RESET: u8 = 2;
pub const KODOSI_VIDEO_SOUND_RATE: usize = 48_000;
/// The ID of a pipe as text, with the zero at its end.
pub const KODOSI_PIPE_NAME_BYTES: usize = 37;
pub const KODOSI_MICROPHONE_RATE: u32 = 16_000;
pub const KODOSI_VOICE_RATE: u32 = 24_000;
pub const KODOSI_PICTURE_QUALITY: u8 = 80;
pub const KODOSI_PICTURE_HEAD_BYTES: usize = 65_536;
pub const KODOSI_PICTURE_MAX_BYTES: u64 = 3_145_728;
pub const KODOSI_FILE_MAX_BYTES: usize = 33_554_432;
pub const KODOSI_PASTE_MAX_FILES: usize = 8;
pub const KODOSI_MESSAGE_MAX_FILES: usize = 8;
pub const KODOSI_MESSAGE_MAX_BYTES: usize = 33_554_432;

const _: () = assert!(KODOSI_PROTOCOL_VERSION == protocol::VERSION);
const _: () =
    assert!(KODOSI_TERMINAL_IMAGE_STORAGE_MAX_BYTES == terminal::TERMINAL_IMAGE_STORAGE_MAX_BYTES);
const _: () = assert!(
    KODOSI_VIDEO_H264 == kodosi_runtime::video::Codec::H264.wire()
        && KODOSI_VIDEO_HEVC == kodosi_runtime::video::Codec::Hevc.wire()
);
const _: () = assert!(KODOSI_VIDEO_SOUND_RATE == stream::sound::RATE);
const _: () = assert!(KODOSI_PIPE_NAME_BYTES == uuid::fmt::Hyphenated::LENGTH + 1);
const _: () = assert!(
    KODOSI_MICROPHONE_RATE == speech::MICROPHONE_RATE && KODOSI_VOICE_RATE == speech::VOICE_RATE
);
const _: () = assert!(
    KODOSI_PICTURE_QUALITY == files::PICTURE_QUALITY
        && KODOSI_PICTURE_HEAD_BYTES == files::PICTURE_HEAD_BYTES
        && KODOSI_PICTURE_MAX_BYTES == files::MOST_KEPT_PICTURE_BYTES
        && KODOSI_FILE_MAX_BYTES == files::MOST_FILE_BYTES
        && KODOSI_PASTE_MAX_FILES == files::MOST_PASTED_FILES
        && KODOSI_MESSAGE_MAX_FILES == files::MOST_MESSAGE_FILES
        && KODOSI_MESSAGE_MAX_BYTES == files::MOST_MESSAGE_BYTES
);

/// The most that one call carries between the app and the runtime.
const MOST_BYTES: usize = 8 * 1024 * 1024;
/// What the command line says when it could not even begin.
const CLI_FAILED: i32 = 70;
const STOP_BUDGET: Duration = Duration::from_secs(10);

type ActivationCb = Option<unsafe extern "C" fn(*const u8, usize, *mut c_void)>;
type EventsCb = Option<unsafe extern "C" fn(*mut c_void)>;
type TerminalDataCb = Option<unsafe extern "C" fn(u64, *const u8, usize, *mut c_void)>;
type TerminalControlCb = Option<unsafe extern "C" fn(u64, *const u8, usize, *mut c_void)>;
type TerminalConnectResultCb = Option<unsafe extern "C" fn(u64, i32, *mut c_void)>;
type TerminalCheckpointCb =
    Option<unsafe extern "C" fn(u64, u16, u16, bool, *const u8, usize, *mut c_void) -> i32>;
type VideoFrameCb =
    Option<unsafe extern "C" fn(*const c_char, *const KodosiVideoFrame, *mut c_void) -> i32>;
type VideoMessageCb = Option<unsafe extern "C" fn(*const c_char, *const u8, usize, *mut c_void)>;
type VideoDetailCb =
    Option<unsafe extern "C" fn(*const c_char, *const KodosiVideoDetail, *mut c_void)>;
type VideoSoundCb =
    Option<unsafe extern "C" fn(*const c_char, u32, *const i16, usize, *mut c_void)>;
type VideoStaleCb = Option<unsafe extern "C" fn(*const c_char, bool, *mut c_void)>;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct KodosiVideoRegion {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[repr(C)]
pub struct KodosiVideoFrame {
    pub codec: u8,
    pub kind: u8,
    /// The size of the picture.
    pub width: u16,
    pub height: u16,
    pub region: *const KodosiVideoRegion,
    pub data: *const u8,
    pub length: usize,
}

/// A place in pixels.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct KodosiVideoPlace {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

/// What changes in the exact pixels that lie over the video.
#[repr(C)]
pub struct KodosiVideoDetail {
    /// `KODOSI_DETAIL_EXACT`, `KODOSI_DETAIL_CLEAR` or `KODOSI_DETAIL_RESET`.
    pub kind: u8,
    /// The size of the picture that it belongs to.
    pub width: u16,
    pub height: u16,
    /// Where the exact pixels go.
    pub area: KodosiVideoPlace,
    /// For exact pixels the parts of the area that get them, and all of it if there are none.
    /// Otherwise the places that show the video again.
    pub places: *const KodosiVideoPlace,
    pub place_count: usize,
    /// The exact pixels of the whole area.
    pub png: *const u8,
    pub length: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct KodosiCallbacks {
    /// Something waits in `kodosi_next_event`. The app hears it once, until it has read everything.
    pub on_events: EventsCb,
    pub on_terminal_data: TerminalDataCb,
    pub on_terminal_control: TerminalControlCb,
    pub on_terminal_connect_result: TerminalConnectResultCb,
    pub on_terminal_checkpoint: TerminalCheckpointCb,
    pub on_video_frame: VideoFrameCb,
    pub on_video_message: VideoMessageCb,
    pub on_video_stale: VideoStaleCb,
    /// Pipe, listener, interleaved 48 kHz stereo PCM, sample count, userdata.
    /// Samples are borrowed for this call only, on the video watch thread.
    pub on_video_sound: VideoSoundCb,
    /// On the same thread as the video frame. The one of a frame comes right before it.
    pub on_video_detail: VideoDetailCb,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct KodosiStartFailure {
    pub code: i32,
    pub host_kind: i32,
    pub host_pid: u32,
    pub host_terminals: u32,
    pub message: [c_char; KODOSI_START_FAILURE_MESSAGE_BYTES],
}

type Started<T> = Result<T, Box<KodosiStartFailure>>;

static LAST_START_FAILURE: Mutex<Option<KodosiStartFailure>> = Mutex::new(None);

/// Runs a start. The app reads why it failed with `kodosi_last_start_failure`.
fn starting<T>(failed: T, start: impl FnOnce() -> Started<T>) -> T {
    let started = catch_unwind(AssertUnwindSafe(start)).unwrap_or_else(|_| {
        let panicked = "The runtime panicked during startup.";
        Err(start_failure(KODOSI_START_FAILED, panicked))
    });
    *lock(&LAST_START_FAILURE) = started.as_ref().err().map(|failure| **failure);
    started.unwrap_or(failed)
}

fn words(error: &Error) -> String {
    error.text().in_language(text::language())
}

fn start_failure(code: i32, message: &str) -> Box<KodosiStartFailure> {
    let mut failure = Box::new(KodosiStartFailure {
        code,
        host_kind: KODOSI_HOST_KIND_UNKNOWN,
        host_pid: 0,
        host_terminals: 0,
        message: [0; KODOSI_START_FAILURE_MESSAGE_BYTES],
    });
    let end = message.floor_char_boundary(KODOSI_START_FAILURE_MESSAGE_BYTES - 1);
    for (slot, byte) in failure.message.iter_mut().zip(&message.as_bytes()[..end]) {
        *slot = c_char::from_ne_bytes([*byte]);
    }
    failure
}

fn start_error(error: impl Into<Error>) -> Box<KodosiStartFailure> {
    let error = error.into();
    let code = match error {
        Error::HostOutdated { .. } => KODOSI_START_HOST_OUTDATED,
        Error::Invalid(_) | Error::Refused(_) => KODOSI_START_REJECTED,
        _ => KODOSI_START_FAILED,
    };
    let mut failure = start_failure(code, &words(&error));
    if let Error::HostOutdated {
        kind,
        pid,
        sessions,
    } = error
    {
        failure.host_kind = match kind {
            HostKind::Foreground => KODOSI_HOST_KIND_FOREGROUND,
            HostKind::Background => KODOSI_HOST_KIND_BACKGROUND,
        };
        failure.host_pid = pid;
        failure.host_terminals = u32::try_from(sessions).unwrap_or(u32::MAX);
    }
    failure
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_stop(handle: *mut c_void) {
    let Some(instance) = instance::known(handle) else {
        return;
    };
    instance.state.close();
    if !CallbackScope::within(&instance.state.gate) {
        instance.state.gate.wait();
        instance.stopped.wait();
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn kodosi_abi_version() -> u32 {
    KODOSI_FFI_ABI_VERSION
}
#[unsafe(no_mangle)]
pub extern "C" fn kodosi_protocol_version() -> u32 {
    KODOSI_PROTOCOL_VERSION
}

#[repr(C)]
pub struct KodosiMemoryUsage {
    pub lines: usize,
    pub max_lines: usize,
    pub max_bytes: usize,
    pub valid: bool,
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_dosi_memory_usage(
    bytes: *const u8,
    len: usize,
) -> KodosiMemoryUsage {
    let usage = unsafe { payload(bytes, len) }
        .ok()
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .map(dosi::memory_usage)
        .unwrap_or_default();
    KodosiMemoryUsage {
        lines: usage.lines,
        max_lines: dosi::MAX_MEMORY_LINES,
        max_bytes: dosi::MAX_MEMORY_BYTES,
        valid: usage.valid,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_set_language(tag: *const c_char) -> i32 {
    done(|| {
        if tag.is_null() {
            return Err(KODOSI_FFI_NULL_HANDLE);
        }
        let tag = unsafe { CStr::from_ptr(tag) };
        let tag = tag.to_str().map_err(|_| KODOSI_FFI_DESER_FAILED)?;
        text::set_language(text::Language::of(tag));
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_failure_words(code: i32, out: *mut c_char, capacity: usize) -> i32 {
    caught(KODOSI_FFI_PANIC, || {
        if out.is_null() || capacity == 0 {
            return KODOSI_FFI_NULL_HANDLE;
        }
        let said = code_words(code).in_language(text::language());
        let end = said.floor_char_boundary(capacity - 1);
        unsafe {
            ptr::copy_nonoverlapping(said.as_ptr().cast::<c_char>(), out, end);
            out.add(end).write(0);
        }
        1
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_last_start_failure(out: *mut KodosiStartFailure) -> i32 {
    caught(KODOSI_FFI_PANIC, || {
        if out.is_null() {
            return KODOSI_FFI_NULL_HANDLE;
        }
        let failure = *lock(&LAST_START_FAILURE);
        failure.map_or(0, |failure| {
            unsafe { out.write(failure) };
            1
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn kodosi_host_stop(force: i32, update: i32) -> i32 {
    caught(KODOSI_FFI_PANIC, || {
        here::stop_host(force != 0, update != 0)
    })
}

#[cfg(unix)]
fn os_argument(bytes: &[u8]) -> Option<OsString> {
    use std::os::unix::ffi::OsStrExt as _;
    Some(std::ffi::OsStr::from_bytes(bytes).to_owned())
}

#[cfg(windows)]
fn os_argument(bytes: &[u8]) -> Option<OsString> {
    std::str::from_utf8(bytes).ok().map(OsString::from)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_cli_main(length: i32, values: *const *const c_char) -> i32 {
    let Ok(count) = usize::try_from(length) else {
        return KODOSI_CLI_NOT_INVOKED;
    };
    if count > 0 && values.is_null() {
        return KODOSI_CLI_NOT_INVOKED;
    }
    let Some(invocation) = (0..count)
        .filter_map(|index| {
            let pointer = unsafe { *values.add(index) };
            (!pointer.is_null()).then(|| os_argument(unsafe { CStr::from_ptr(pointer) }.to_bytes()))
        })
        .collect::<Option<Vec<OsString>>>()
    else {
        return CLI_FAILED;
    };
    here::run_cli(invocation)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_send_command(
    handle: *mut c_void,
    bytes: *const u8,
    len: usize,
) -> i32 {
    with_instance(handle, |instance| {
        if len > kodosi_runtime::limits::MAX_COMMAND_BYTES {
            return Err(KODOSI_FFI_PAYLOAD_TOO_LARGE);
        }
        let bytes = unsafe { payload(bytes, len) }?;
        let error = match serde_json::from_slice(bytes) {
            Ok(envelope) => return dispatch(instance, envelope),
            Err(error) => error,
        };
        let answer = serde_json::from_slice(bytes)
            .ok()
            .and_then(|command| refusal(&command, &error))
            .ok_or(KODOSI_FFI_DESER_FAILED)?;
        instance.state.event(answer);
        Ok(())
    })
}

/// Sends a whole frame through a pipe that the app opened with `pipe.open`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_pipe_send(
    handle: *mut c_void,
    pipe: *const c_char,
    bytes: *const u8,
    len: usize,
) -> i32 {
    with_instance(handle, |instance| {
        let pipe = unsafe { id(pipe) }?;
        let frame = unsafe { payload_up_to(kodosi_runtime::pipe::MOST_PIPE_FRAME, bytes, len) }?;
        instance
            .link
            .frame(pipe, bytes::Bytes::copy_from_slice(frame))
    })
}

/// The answer to a command that was not taken. A check says why in its own words, which a person can
/// read. A command that cannot be read at all is a fault of the app.
fn refusal(command: &Value, error: &serde_json::Error) -> Option<Value> {
    let field = |name| command.get(name).and_then(Value::as_str);
    let (request, operation) = (field("requestId")?, field("type")?);
    if !protocol::answers(operation) {
        return None;
    }
    let message =
        CommandEnvelope::refusal(command).unwrap_or_else(|| text::Text::plain(error.to_string()));
    let mut refusal = json!(EventBody::failed(request, operation, message, None));
    for scope in ["accountUserId", "accountEpoch"] {
        refusal[scope] = command[scope].clone();
    }
    Some(refusal)
}

/// What a person does to one view of a terminal goes with that view, everything else to the runtime.
fn dispatch(instance: &Arc<Instance>, envelope: CommandEnvelope) -> Done {
    use protocol::Command::{Blur, Focus, Resize};
    let view = match &envelope.command {
        Resize { view, .. } | Focus { view, .. } | Blur { view, .. } => *view,
        _ => return instance.link.command(envelope),
    };
    let view = instance.state.view(view)?;
    view.showing(|connected| connected.control(instance, &view, envelope))
}

#[cfg(test)]
mod tests;
