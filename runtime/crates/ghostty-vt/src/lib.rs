//! Ghostty's terminal, safe to use.
#![expect(
    unsafe_code,
    reason = "Only this crate calls Ghostty's C terminal library"
)]
#![allow(
    non_upper_case_globals,
    reason = "the constants of Ghostty's C interface keep the names that it gives them"
)]
#![cfg_attr(
    test,
    allow(
        clippy::expect_used,
        reason = "tests use panic-on-error assertions for failure clarity"
    )
)]

mod effects;
mod format;
mod snapshot;
#[cfg(test)]
mod tests;

use std::{ffi::c_void, mem, ptr};

use ghostty_vt_sys::*;

use effects::Callbacks;
pub use effects::{
    ContextAction, ContextSignal, Effect, ProgramStatus, ProgramStatusKind, ProgramStatusState,
    ProgressState,
};
pub use snapshot::{SnapshotHeader, SnapshotLimits};

pub const IMAGE_STORAGE_MAX_BYTES: u64 = 64 * 1024 * 1024;

const LIMITS: Limits = Limits {
    continuation_bytes: 1024 * 1024,
    scrollback_bytes: 64 * 1024 * 1024,
    scrollback_lines: 1024,
    image_bytes: IMAGE_STORAGE_MAX_BYTES,
};

const COLOR_SCHEME_REPORTS: u16 = 2031;
const FOCUS_REPORTS: u16 = 1004;
const BRACKETED_PASTE: u16 = 2004;
const GRAPHEME_CLUSTERS: u16 = 2027;

/// What a terminal keeps at most.
#[derive(Clone, Copy)]
struct Limits {
    continuation_bytes: usize,
    scrollback_bytes: usize,
    scrollback_lines: usize,
    image_bytes: u64,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TerminalPolicy {
    /// The program runs in a Windows console, which draws the screen itself.
    pub console: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalState {
    pub rows: u16,
    pub cols: u16,
    pub cursor_x: u16,
    pub cursor_y: u16,
    pub cursor_visible: bool,
    pub cursor_at_prompt: bool,
    pub alternate_screen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompressionProgress {
    Unsupported,
    Pending,
    Complete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Colors {
    pub foreground: [u8; 3],
    pub background: [u8; 3],
    pub cursor: [u8; 3],
    pub ansi: [[u8; 3]; 16],
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ColorScheme {
    #[default]
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    OutOfMemory,
    InvalidValue,
    OutOfSpace,
    NoValue,
    Io,
    LimitExceeded,
    CallbackRejected,
    ProcessingFailed,
    UnexpectedResult(i32),
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "libghostty-vt error: {self:?}")
    }
}

impl std::error::Error for Error {}

const fn result(value: GhosttyResult) -> Result<(), Error> {
    match value {
        GhosttyResult_GHOSTTY_SUCCESS => Ok(()),
        GhosttyResult_GHOSTTY_OUT_OF_MEMORY => Err(Error::OutOfMemory),
        GhosttyResult_GHOSTTY_INVALID_VALUE => Err(Error::InvalidValue),
        GhosttyResult_GHOSTTY_OUT_OF_SPACE => Err(Error::OutOfSpace),
        GhosttyResult_GHOSTTY_NO_VALUE => Err(Error::NoValue),
        GhosttyResult_GHOSTTY_IO_ERROR => Err(Error::Io),
        GhosttyResult_GHOSTTY_LIMIT_EXCEEDED => Err(Error::LimitExceeded),
        other => Err(Error::UnexpectedResult(other)),
    }
}

const fn pointer<T>(value: &T) -> *const c_void {
    ptr::from_ref(value).cast()
}

/// It stays on the thread that made it.
pub struct Terminal {
    raw: GhosttyTerminal,
    callbacks: Box<Callbacks>,
}

impl Terminal {
    pub fn new(cols: u16, rows: u16, policy: TerminalPolicy) -> Result<Self, Error> {
        let mut terminal = Self::open(cols, rows, LIMITS)?;
        if policy.console {
            let graphemes = GhosttyTerminalModeConfig {
                mode: GRAPHEME_CLUSTERS,
                value: true,
            };
            terminal.set(
                GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_MODE_DEFAULT,
                &graphemes,
            )?;
            terminal.set(GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_MODE, &graphemes)?;
            terminal.keep_scrollback_on_resize()?;
        }
        Ok(terminal)
    }

    pub fn from_snapshot(snapshot: &[u8], policy: TerminalPolicy) -> Result<Self, Error> {
        let mut terminal = Self::restore(snapshot, LIMITS)?;
        if policy.console {
            terminal.keep_scrollback_on_resize()?;
        }
        Ok(terminal)
    }

    fn open(cols: u16, rows: u16, limits: Limits) -> Result<Self, Error> {
        let mut raw = ptr::null_mut();
        result(unsafe { ghostty_terminal_new(ptr::null(), &raw mut raw, cols, rows) })?;
        let mut terminal = Self::adopt(raw)?;
        terminal.configure(limits)?;
        Ok(terminal)
    }

    fn adopt(raw: GhosttyTerminal) -> Result<Self, Error> {
        if raw.is_null() {
            return Err(Error::InvalidValue);
        }
        Ok(Self {
            raw,
            callbacks: Box::default(),
        })
    }

    fn configure(&mut self, limits: Limits) -> Result<(), Error> {
        let state = self.state()?;
        self.callbacks.size.rows = state.rows;
        self.callbacks.size.columns = state.cols;
        let callbacks = ptr::from_mut(self.callbacks.as_mut()).cast::<c_void>();
        self.set_raw(
            GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_USERDATA,
            callbacks.cast_const(),
        )?;
        for (option, callback) in effects::callbacks() {
            self.set_raw(option, callback)?;
        }
        let terminfo = b"xterm-ghostty";
        let terminfo = GhosttyString {
            ptr: terminfo.as_ptr(),
            len: terminfo.len(),
        };
        for (option, value) in [
            (
                GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_CONTINUATION_MAX_BYTES,
                pointer(&limits.continuation_bytes),
            ),
            (
                GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_SCROLLBACK_MAX_BYTES,
                pointer(&limits.scrollback_bytes),
            ),
            (
                GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_SCROLLBACK_MAX_LINES,
                pointer(&limits.scrollback_lines),
            ),
            (
                GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_KITTY_IMAGE_STORAGE_LIMIT,
                pointer(&limits.image_bytes),
            ),
            (
                GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_TITLE_REPORT,
                pointer(&false),
            ),
            (
                GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_TERMINFO_NAME,
                pointer(&terminfo),
            ),
        ] {
            self.set_raw(option, value)?;
        }
        Ok(())
    }

    fn keep_scrollback_on_resize(&mut self) -> Result<(), Error> {
        self.set(
            GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_RESIZE_PULL_SCROLLBACK,
            &false,
        )
    }

    /// The terminal, as long as everything that it reported has arrived.
    fn healthy(&self) -> Result<GhosttyTerminal, Error> {
        (!self.callbacks.failed)
            .then_some(self.raw)
            .ok_or(Error::CallbackRejected)
    }

    fn set<T>(&mut self, option: GhosttyTerminalOption, value: &T) -> Result<(), Error> {
        self.set_raw(option, pointer(value))
    }

    fn set_raw(
        &mut self,
        option: GhosttyTerminalOption,
        value: *const c_void,
    ) -> Result<(), Error> {
        result(unsafe { ghostty_terminal_set(self.healthy()?, option, value) })
    }

    /// Gives `value` back as the library filled it. It must have the type that belongs to `data`.
    fn get<T>(&self, data: GhosttyTerminalData, mut value: T) -> Result<T, Error> {
        result(unsafe { ghostty_terminal_get(self.healthy()?, data, (&raw mut value).cast()) })?;
        Ok(value)
    }

    fn mode(&self, mode: u16) -> Result<bool, Error> {
        let config = GhosttyTerminalModeConfig { mode, value: false };
        let config = self.get(GhosttyTerminalData_GHOSTTY_TERMINAL_DATA_MODE, config)?;
        Ok(config.value)
    }

    pub fn state(&mut self) -> Result<TerminalState, Error> {
        let screen: GhosttyTerminalScreen =
            self.get(GhosttyTerminalData_GHOSTTY_TERMINAL_DATA_ACTIVE_SCREEN, 0)?;
        Ok(TerminalState {
            rows: self.get(GhosttyTerminalData_GHOSTTY_TERMINAL_DATA_ROWS, 0)?,
            cols: self.get(GhosttyTerminalData_GHOSTTY_TERMINAL_DATA_COLS, 0)?,
            cursor_x: self.get(GhosttyTerminalData_GHOSTTY_TERMINAL_DATA_CURSOR_X, 0)?,
            cursor_y: self.get(GhosttyTerminalData_GHOSTTY_TERMINAL_DATA_CURSOR_Y, 0)?,
            cursor_visible: self.get(
                GhosttyTerminalData_GHOSTTY_TERMINAL_DATA_CURSOR_VISIBLE,
                false,
            )?,
            cursor_at_prompt: self.get(
                GhosttyTerminalData_GHOSTTY_TERMINAL_DATA_CURSOR_AT_PROMPT,
                false,
            )?,
            alternate_screen: screen == GhosttyTerminalScreen_GHOSTTY_TERMINAL_SCREEN_ALTERNATE,
        })
    }

    pub fn write(&mut self, bytes: &[u8]) -> Result<Vec<Effect>, Error> {
        unsafe { ghostty_terminal_vt_write(self.healthy()?, bytes.as_ptr(), bytes.len()) };
        if self.get(
            GhosttyTerminalData_GHOSTTY_TERMINAL_DATA_VT_PROCESSING_ERROR,
            false,
        )? {
            return Err(Error::ProcessingFailed);
        }
        Ok(mem::take(&mut self.callbacks.effects))
    }

    pub fn resize(
        &mut self,
        cols: u16,
        rows: u16,
        cell_width_px: u32,
        cell_height_px: u32,
    ) -> Result<Vec<Effect>, Error> {
        result(unsafe {
            ghostty_terminal_resize(self.healthy()?, cols, rows, cell_width_px, cell_height_px)
        })?;
        self.healthy()?;
        self.callbacks.size = GhosttySizeReportSize {
            rows,
            columns: cols,
            cell_width: cell_width_px,
            cell_height: cell_height_px,
        };
        Ok(mem::take(&mut self.callbacks.effects))
    }

    pub fn report_version(&mut self, version: &'static str) -> Result<(), Error> {
        self.callbacks.version = version;
        self.set_raw(
            GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_XTVERSION,
            effects::version as *const c_void,
        )
    }

    pub fn set_default_colors(&mut self, colors: &Colors) -> Result<(), Error> {
        let rgb = |[r, g, b]: [u8; 3]| GhosttyColorRgb { r, g, b };
        self.set(
            GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_COLOR_FOREGROUND,
            &rgb(colors.foreground),
        )?;
        self.set(
            GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_COLOR_BACKGROUND,
            &rgb(colors.background),
        )?;
        self.set(
            GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_COLOR_CURSOR,
            &rgb(colors.cursor),
        )?;
        let mut palette = self.get(
            GhosttyTerminalData_GHOSTTY_TERMINAL_DATA_COLOR_PALETTE_DEFAULT,
            [GhosttyColorRgb::default(); 256],
        )?;
        palette[..colors.ansi.len()].copy_from_slice(&colors.ansi.map(rgb));
        self.set(
            GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_COLOR_PALETTE,
            &palette,
        )
    }

    pub fn set_color_scheme(&mut self, scheme: ColorScheme) -> Result<(), Error> {
        self.healthy()?;
        self.callbacks.color_scheme = scheme;
        Ok(())
    }

    /// What a program reads when it asked to hear of another look.
    pub fn color_scheme_report(&mut self) -> Result<Vec<u8>, Error> {
        let report: &[u8] = match self.callbacks.color_scheme {
            _ if !self.mode(COLOR_SCHEME_REPORTS)? => b"",
            ColorScheme::Dark => b"\x1b[?997;1n",
            ColorScheme::Light => b"\x1b[?997;2n",
        };
        Ok(report.to_vec())
    }

    pub fn encode_focus(&mut self, focused: bool) -> Result<Vec<u8>, Error> {
        let report: &[u8] = match focused {
            _ if !self.mode(FOCUS_REPORTS)? => b"",
            true => b"\x1b[I",
            false => b"\x1b[O",
        };
        Ok(report.to_vec())
    }

    pub fn encode_paste(&mut self, text: &str) -> Result<Vec<u8>, Error> {
        let bracketed = self.mode(BRACKETED_PASTE)?;
        if text
            .chars()
            .any(|c| c.is_control() && !(bracketed && matches!(c, '\n' | '\r' | '\t')))
        {
            return Err(Error::InvalidValue);
        }
        Ok(if bracketed {
            [b"\x1b[200~".as_slice(), text.as_bytes(), b"\x1b[201~"].concat()
        } else {
            text.as_bytes().to_vec()
        })
    }

    pub fn compression_activity(&mut self) -> Result<u64, Error> {
        let mut activity = 0;
        result(unsafe {
            ghostty_terminal_compression_activity(self.healthy()?, &raw mut activity)
        })?;
        Ok(activity)
    }

    pub fn compress_incremental(&mut self) -> Result<CompressionProgress, Error> {
        let mut progress = 0;
        result(unsafe {
            ghostty_terminal_compress(
                self.healthy()?,
                GhosttyTerminalCompressionMode_GHOSTTY_TERMINAL_COMPRESSION_MODE_INCREMENTAL,
                &raw mut progress,
            )
        })?;
        match progress {
            GhosttyTerminalCompressionResult_GHOSTTY_TERMINAL_COMPRESSION_RESULT_UNSUPPORTED => {
                Ok(CompressionProgress::Unsupported)
            }
            GhosttyTerminalCompressionResult_GHOSTTY_TERMINAL_COMPRESSION_RESULT_PENDING => {
                Ok(CompressionProgress::Pending)
            }
            GhosttyTerminalCompressionResult_GHOSTTY_TERMINAL_COMPRESSION_RESULT_COMPLETE => {
                Ok(CompressionProgress::Complete)
            }
            _ => Err(Error::InvalidValue),
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        unsafe { ghostty_terminal_free(self.raw) };
    }
}
