use std::{
    collections::{HashMap, HashSet},
    ffi::{CStr, CString, OsString, c_char, c_void},
    panic::AssertUnwindSafe,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, OnceLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use bytes::Bytes;
use kodosi_runtime::{CommandEnvelope, Config, Error, dosi, protocol::Command, terminal};
#[cfg(feature = "host")]
use kodosi_runtime::{HostKind, local_host};
use tokio::{runtime::Runtime as Executor, task::JoinSet};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[cfg(target_os = "android")]
mod android;
mod app;
mod callbacks;
mod instance;
#[cfg_attr(feature = "host", path = "host_link.rs")]
#[cfg_attr(not(feature = "host"), path = "viewer_link.rs")]
mod link;
mod links;
mod pending;
mod picture;
mod prose;
mod stage;
mod subscriptions;
#[cfg(all(feature = "talk", not(feature = "host")))]
mod talk;
mod terminal_bridge;
mod video;

pub use app::{kodosi_close_app, kodosi_forward_activation, kodosi_log, kodosi_prepare};
pub use instance::kodosi_start;

use callbacks::{CallbackScope, Gate, State, UserData, lock};
use instance::{Instance, caught, code, failure, handles, instance, payload, text};
use subscriptions::{SubscriptionState, Subscriptions};
#[cfg(all(feature = "talk", not(feature = "host")))]
pub use talk::*;
pub use terminal_bridge::*;
pub use video::{kodosi_video_restart, kodosi_video_unwatch, kodosi_video_watch};

pub const KODOSI_FFI_ABI_VERSION: u32 = 19;
pub const KODOSI_MAX_FRAME_BYTES: usize = 8_388_608;
pub const KODOSI_TERMINAL_SNAPSHOT_MAX_BYTES: usize = 281_018_368;
pub const KODOSI_TERMINAL_IMAGE_STORAGE_MAX_BYTES: u64 = 67_108_864;
pub const KODOSI_TERMINAL_CONTROL_MAX_BYTES: usize = 65_536;
pub const KODOSI_FFI_OK: i32 = 0;
pub const KODOSI_FFI_NULL_HANDLE: i32 = 2;
pub const KODOSI_FFI_DESER_FAILED: i32 = 3;
pub const KODOSI_FFI_PAYLOAD_TOO_LARGE: i32 = 4;
pub const KODOSI_FFI_RUNTIME_STOPPED: i32 = 5;
pub const KODOSI_FFI_BUSY: i32 = 6;
pub const KODOSI_FFI_SESSION_NOT_FOUND: i32 = 7;
pub const KODOSI_FFI_STALE_SUBSCRIPTION: i32 = 8;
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
pub const KODOSI_CLI_FAILED: i32 = 70;
pub const KODOSI_APP_OWNER: i32 = 0;
pub const KODOSI_APP_SECONDARY: i32 = 1;
pub const KODOSI_APP_FORWARDED: i32 = 2;
pub const KODOSI_APP_FAILED: i32 = 3;
pub const KODOSI_ACTIVATION_MAX_BYTES: usize = 16_384;
pub const KODOSI_LOG_INFO: i32 = 0;
pub const KODOSI_LOG_WARNING: i32 = 1;
pub const KODOSI_LOG_ERROR: i32 = 2;
pub const KODOSI_VIDEO_TAKEN: i32 = 0;
pub const KODOSI_VIDEO_FAILED: i32 = 1;
pub const KODOSI_VIDEO_H264: u8 = 0;
pub const KODOSI_VIDEO_HEVC: u8 = 1;
pub const KODOSI_VIDEO_DELTA: u8 = 0;
pub const KODOSI_VIDEO_KEY: u8 = 1;
pub const KODOSI_VIDEO_ANCHOR: u8 = 2;
pub const KODOSI_PICTURE_QUALITY: u8 = 80;
pub const KODOSI_PICTURE_HEAD_BYTES: usize = 65_536;
pub const KODOSI_PICTURE_MAX_BYTES: u64 = 3_145_728;
pub const KODOSI_FILE_MAX_BYTES: usize = 33_554_432;
pub const KODOSI_PASTE_MAX_FILES: usize = 8;
pub const KODOSI_MESSAGE_MAX_FILES: usize = 8;
pub const KODOSI_MESSAGE_MAX_BYTES: usize = 33_554_432;

#[cfg(feature = "host")]
const _: () = assert!(KODOSI_ACTIVATION_MAX_BYTES == local_host::MAX_ACTIVATION_BYTES);
const _: () = assert!(KODOSI_TERMINAL_SNAPSHOT_MAX_BYTES == terminal::TERMINAL_SNAPSHOT_MAX_BYTES);
const _: () =
    assert!(KODOSI_TERMINAL_IMAGE_STORAGE_MAX_BYTES == terminal::TERMINAL_IMAGE_STORAGE_MAX_BYTES);
const _: () = assert!(
    KODOSI_VIDEO_H264 == kodosi_runtime::video::Codec::H264.wire()
        && KODOSI_VIDEO_HEVC == kodosi_runtime::video::Codec::Hevc.wire()
);
const _: () = assert!(
    KODOSI_PICTURE_QUALITY == terminal::PICTURE_QUALITY
        && KODOSI_PICTURE_HEAD_BYTES == terminal::PICTURE_HEAD_BYTES
        && KODOSI_PICTURE_MAX_BYTES == terminal::MOST_KEPT_PICTURE_BYTES
        && KODOSI_FILE_MAX_BYTES == terminal::MOST_FILE_BYTES
        && KODOSI_PASTE_MAX_FILES == terminal::MOST_PASTED_FILES
        && KODOSI_MESSAGE_MAX_FILES == terminal::MOST_MESSAGE_FILES
        && KODOSI_MESSAGE_MAX_BYTES == terminal::MOST_MESSAGE_BYTES
);

const MAX_SUBSCRIPTIONS: usize = 4_096;
const STOP_BUDGET: Duration = Duration::from_secs(10);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static NEXT_HANDLE: AtomicUsize = AtomicUsize::new(1);
static HANDLES: OnceLock<Mutex<HashMap<usize, Arc<Instance>>>> = OnceLock::new();

type EventCb = Option<unsafe extern "C" fn(*const u8, usize, *mut c_void)>;
type TerminalDataCb = Option<
    unsafe extern "C" fn(*const c_char, *const c_char, u64, u64, *const u8, usize, *mut c_void),
>;
type TerminalControlCb =
    Option<unsafe extern "C" fn(*const c_char, *const c_char, u64, *const u8, usize, *mut c_void)>;
type TerminalConnectResultCb =
    Option<unsafe extern "C" fn(*const c_char, *const c_char, u64, i32, *mut c_void)>;
type TerminalCheckpointCb = Option<
    unsafe extern "C" fn(
        *const c_char,
        *const c_char,
        u64,
        u64,
        u16,
        u16,
        bool,
        *const u8,
        usize,
        *mut c_void,
    ) -> i32,
>;
type VideoFrameCb =
    Option<unsafe extern "C" fn(*const c_char, *const KodosiVideoFrame, *mut c_void) -> i32>;
type VideoMessageCb = Option<unsafe extern "C" fn(*const c_char, *const u8, usize, *mut c_void)>;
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
    pub region: *const KodosiVideoRegion,
    pub data: *const u8,
    pub length: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct KodosiCallbacks {
    pub on_event: EventCb,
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
    /// Borrowed Selkies still update, on the same thread as the video frame.
    pub on_video_detail: VideoMessageCb,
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

static LAST_START_FAILURE: Mutex<Option<KodosiStartFailure>> = Mutex::new(None);

fn words(error: &Error) -> String {
    error.text().in_language(kodosi_runtime::text::language())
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

#[cfg(feature = "host")]
fn start_error(error: &Error) -> Box<KodosiStartFailure> {
    match error {
        Error::HostOutdated {
            kind,
            pid,
            sessions,
        } => {
            let mut failure = start_failure(KODOSI_START_HOST_OUTDATED, &words(error));
            failure.host_kind = match kind {
                HostKind::Foreground => KODOSI_HOST_KIND_FOREGROUND,
                HostKind::Background => KODOSI_HOST_KIND_BACKGROUND,
            };
            failure.host_pid = *pid;
            failure.host_terminals = u32::try_from(*sessions).unwrap_or(u32::MAX);
            failure
        }
        Error::Invalid(_) | Error::Refused(_) => {
            start_failure(KODOSI_START_REJECTED, &words(error))
        }
        _ => start_failure(KODOSI_START_FAILED, &words(error)),
    }
}

fn record_start_failure(failure: Option<&KodosiStartFailure>) {
    *lock(&LAST_START_FAILURE) = failure.copied();
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_stop(handle: *mut c_void) {
    let Some(instance) = ({ lock(handles()).get(&(handle as usize)).cloned() }) else {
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
    kodosi_runtime::protocol::VERSION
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
    caught(|| {
        if tag.is_null() {
            return KODOSI_FFI_NULL_HANDLE;
        }
        let Ok(tag) = unsafe { CStr::from_ptr(tag) }.to_str() else {
            return KODOSI_FFI_DESER_FAILED;
        };
        kodosi_runtime::text::set_language(kodosi_runtime::text::Language::of(tag));
        KODOSI_FFI_OK
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_failure_words(code: i32, out: *mut c_char, capacity: usize) -> i32 {
    caught(|| {
        if out.is_null() || capacity == 0 {
            return KODOSI_FFI_NULL_HANDLE;
        }
        let Some(error) = failure(code) else {
            return 0;
        };
        let said = words(&error);
        let end = said.floor_char_boundary(capacity - 1);
        unsafe {
            std::ptr::copy_nonoverlapping(said.as_ptr().cast::<c_char>(), out, end);
            out.add(end).write(0);
        }
        1
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_last_start_failure(out: *mut KodosiStartFailure) -> i32 {
    caught(|| {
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
    caught(|| stop_host(force != 0, update != 0))
}

#[cfg(feature = "host")]
fn stop_host(force: bool, update: bool) -> i32 {
    let Ok(config) = app::config() else {
        return KODOSI_HOST_STOP_FAILED;
    };
    let Ok(executor) = Executor::new() else {
        return KODOSI_HOST_STOP_FAILED;
    };
    match executor.block_on(local_host::stop_other_host(
        &config.data_root,
        force,
        update,
    )) {
        Ok(()) => KODOSI_HOST_STOP_ACCEPTED,
        Err(Error::HostBusy(_)) => KODOSI_HOST_STOP_REFUSED,
        Err(Error::Io(error))
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) =>
        {
            KODOSI_HOST_STOP_UNREACHABLE
        }
        Err(_) => KODOSI_HOST_STOP_FAILED,
    }
}

#[cfg(not(feature = "host"))]
const fn stop_host(_force: bool, _update: bool) -> i32 {
    KODOSI_HOST_STOP_UNREACHABLE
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
        return KODOSI_CLI_FAILED;
    };
    run_cli(invocation)
}

#[cfg(feature = "host")]
fn run_cli(invocation: Vec<OsString>) -> i32 {
    if !kodosi_runtime::cli::is_invocation(&invocation) {
        return KODOSI_CLI_NOT_INVOKED;
    }
    kodosi_os::process::reset_signals();
    std::panic::catch_unwind(AssertUnwindSafe(|| {
        Executor::new().map_or(KODOSI_CLI_FAILED, |executor| {
            i32::from(executor.block_on(kodosi_runtime::cli::run_with(invocation)))
        })
    }))
    .unwrap_or(KODOSI_CLI_FAILED)
}

#[cfg(not(feature = "host"))]
fn run_cli(invocation: Vec<OsString>) -> i32 {
    drop(invocation);
    KODOSI_CLI_NOT_INVOKED
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_send_command(
    handle: *mut c_void,
    bytes: *const u8,
    len: usize,
) -> i32 {
    caught(|| {
        let Some(instance) = instance(handle) else {
            return KODOSI_FFI_NULL_HANDLE;
        };
        if len > kodosi_runtime::protocol::MAX_COMMAND_BYTES {
            return KODOSI_FFI_PAYLOAD_TOO_LARGE;
        }
        let bytes = match unsafe { payload(bytes, len) } {
            Ok(value) => value,
            Err(error) => return error,
        };
        let envelope = match serde_json::from_slice::<CommandEnvelope>(bytes) {
            Ok(envelope) => envelope,
            Err(error) => {
                let Ok(value) = serde_json::from_slice(bytes) else {
                    return KODOSI_FFI_DESER_FAILED;
                };
                return refusal(&value, &error.to_string()).map_or(
                    KODOSI_FFI_DESER_FAILED,
                    |answer| {
                        instance.state.event(answer);
                        KODOSI_FFI_OK
                    },
                );
            }
        };
        dispatch(&instance, envelope)
    })
}

fn refusal(command: &serde_json::Value, message: &str) -> Option<serde_json::Value> {
    let field = |name| command.get(name).and_then(serde_json::Value::as_str);
    let (request, operation) = (field("requestId")?, field("type")?);
    if !kodosi_runtime::protocol::answers(operation) {
        return None;
    }
    let area = operation.split('.').next().unwrap_or(operation);
    Some(serde_json::json!({
        "type": format!("{area}.error"),
        "requestId": request,
        "operation": operation,
        "message": message,
        "accountUserId": command.get("accountUserId"),
        "accountEpoch": command.get("accountEpoch"),
    }))
}

fn dispatch(instance: &Instance, envelope: CommandEnvelope) -> i32 {
    let (session, subscription, generation, incarnation) = match &envelope.command {
        Command::Resize {
            session_id,
            identity,
        } => (
            session_id,
            &identity.subscription_id,
            identity.subscription_generation,
            &identity.expected_runtime_incarnation_id,
        ),
        Command::Focus {
            session_id,
            expected_runtime_incarnation_id,
            client_id,
            subscription_generation,
            ..
        }
        | Command::Blur {
            session_id,
            expected_runtime_incarnation_id,
            client_id,
            subscription_generation,
            ..
        } => (
            session_id,
            client_id,
            *subscription_generation,
            expected_runtime_incarnation_id,
        ),
        _ => return instance.link.command(envelope),
    };
    let (Ok(session), Ok(incarnation)) = (Uuid::parse_str(session), Uuid::parse_str(incarnation))
    else {
        return KODOSI_FFI_DESER_FAILED;
    };
    let Some(entry) = instance
        .state
        .subscription(session, subscription, generation)
    else {
        return KODOSI_FFI_STALE_SUBSCRIPTION;
    };
    let guard = lock(&entry.connected);
    let Some(connected) = guard.as_ref() else {
        return KODOSI_FFI_SESSION_NOT_FOUND;
    };
    if connected.incarnation != incarnation {
        return KODOSI_FFI_STALE_SUBSCRIPTION;
    }
    let result = connected.control(instance, &entry, envelope);
    drop(guard);
    result
}

#[cfg(test)]
mod tests;
