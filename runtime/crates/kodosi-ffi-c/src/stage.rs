use std::panic::AssertUnwindSafe;

use crate::instance::payload;
use crate::{KODOSI_FFI_DESER_FAILED, KODOSI_FFI_PANIC};

/// Takes the stage of a desktop app one step, by the rules of every desktop app. `stage` is the
/// JSON that the step before gave as `stage`, or nothing for a new stage, and `action` is what
/// happened. Writes the next stage, what the app does now and what it saves as JSON to `out`, and
/// returns its length in bytes, which is larger than `capacity` when `out` is too small, or a
/// negative error code. A phone has no stage.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_stage_step(
    stage: *const u8,
    stage_length: usize,
    action: *const u8,
    action_length: usize,
    out: *mut u8,
    capacity: usize,
) -> i64 {
    std::panic::catch_unwind(AssertUnwindSafe(|| {
        let (Ok(stage), Ok(action)) = (unsafe { payload(stage, stage_length) }, unsafe {
            payload(action, action_length)
        }) else {
            return -i64::from(KODOSI_FFI_DESER_FAILED);
        };
        let step = match step(stage, action) {
            Ok(step) => step,
            Err(code) => return -i64::from(code),
        };
        if step.len() <= capacity && !out.is_null() {
            unsafe { std::ptr::copy_nonoverlapping(step.as_ptr(), out, step.len()) };
        }
        i64::try_from(step.len()).unwrap_or(i64::MAX)
    }))
    .unwrap_or_else(|_| i64::from(KODOSI_FFI_PANIC))
}

/// The step as JSON, or the error code.
#[cfg(feature = "host")]
fn step(stage: &[u8], action: &[u8]) -> Result<Vec<u8>, i32> {
    use kodosi_runtime::stage::{Stage, step};
    let stage = if stage.is_empty() {
        Ok(Stage::default())
    } else {
        serde_json::from_slice(stage)
    };
    let (Ok(stage), Ok(action)) = (stage, serde_json::from_slice(action)) else {
        return Err(KODOSI_FFI_DESER_FAILED);
    };
    serde_json::to_vec(&step(stage, action)).map_err(|_| KODOSI_FFI_DESER_FAILED)
}

#[cfg(not(feature = "host"))]
fn step(_stage: &[u8], _action: &[u8]) -> Result<Vec<u8>, i32> {
    Err(crate::KODOSI_FFI_PLATFORM_FAILED)
}
