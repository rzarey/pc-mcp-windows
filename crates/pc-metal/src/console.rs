#![allow(unsafe_code)]

//! Win32 Console API raw-mode, terminal size, and timeout-bounded input reader.
//!
//! On non-Windows targets, provides no-op stubs so callers can compile
//! cross-platform without conditional compilation boilerplate.

use std::io;

#[cfg(windows)]
mod win32 {
    use core::ffi::c_void;

    pub(super) const STD_INPUT_HANDLE: u32 = (-10i32) as u32;
    pub(super) const STD_OUTPUT_HANDLE: u32 = (-11i32) as u32;
    pub(super) const INVALID_HANDLE_VALUE: isize = -1;
    pub(super) const CP_UTF8: u32 = 65001;

    pub(super) const ENABLE_PROCESSED_INPUT: u32 = 0x0001;
    pub(super) const ENABLE_LINE_INPUT: u32 = 0x0002;
    pub(super) const ENABLE_ECHO_INPUT: u32 = 0x0004;
    pub(super) const ENABLE_MOUSE_INPUT: u32 = 0x0010;
    pub(super) const ENABLE_QUICK_EDIT_MODE: u32 = 0x0040;
    pub(super) const ENABLE_EXTENDED_FLAGS: u32 = 0x0080;
    pub(super) const ENABLE_VIRTUAL_TERMINAL_INPUT: u32 = 0x0200;

    pub(super) const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;

    pub(super) const WAIT_OBJECT_0: u32 = 0x0000_0000;
    pub(super) const WAIT_TIMEOUT: u32 = 0x0000_0102;
    pub(super) const WAIT_FAILED: u32 = 0xFFFF_FFFF;

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct Coord {
        pub x: i16,
        pub y: i16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct SmallRect {
        pub left: i16,
        pub top: i16,
        pub right: i16,
        pub bottom: i16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct ConsoleScreenBufferInfo {
        pub dw_size: Coord,
        pub dw_cursor_position: Coord,
        pub w_attributes: u16,
        pub sr_window: SmallRect,
        pub dw_maximum_window_size: Coord,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct KeyEventRecord {
        pub b_key_down: i32,
        pub w_repeat_count: u16,
        pub w_virtual_key_code: u16,
        pub w_virtual_scan_code: u16,
        pub u_char: u16,
        pub dw_control_key_state: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct MouseEventRecord {
        pub dw_mouse_position: Coord,
        pub dw_button_state: u32,
        pub dw_control_key_state: u32,
        pub dw_event_flags: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) union EventUnion {
        pub key_event: KeyEventRecord,
        pub mouse_event: MouseEventRecord,
        pub _pad: [u32; 4],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct InputRecord {
        pub event_type: u16,
        pub _pad: u16,
        pub event: EventUnion,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub(super) fn GetStdHandle(n_std_handle: u32) -> isize;
        pub(super) fn GetConsoleMode(h_console_handle: isize, lp_mode: *mut u32) -> i32;
        pub(super) fn SetConsoleMode(h_console_handle: isize, dw_mode: u32) -> i32;
        pub(super) fn GetConsoleCP() -> u32;
        pub(super) fn SetConsoleCP(w_code_page_id: u32) -> i32;
        pub(super) fn GetConsoleOutputCP() -> u32;
        pub(super) fn SetConsoleOutputCP(w_code_page_id: u32) -> i32;
        pub(super) fn GetConsoleScreenBufferInfo(
            h_console_output: isize,
            lp_console_screen_buffer_info: *mut ConsoleScreenBufferInfo,
        ) -> i32;
        pub(super) fn WaitForSingleObject(h_handle: isize, dw_milliseconds: u32) -> u32;
        pub(super) fn ReadConsoleInputW(
            h_console_input: isize,
            lp_buffer: *mut InputRecord,
            n_length: u32,
            lp_number_of_events_read: *mut u32,
        ) -> i32;
        pub(super) fn FlushConsoleInputBuffer(h_console_input: isize) -> i32;
    }

    pub(super) fn valid_handle(h: isize) -> Option<isize> {
        if h == 0 || h == INVALID_HANDLE_VALUE {
            None
        } else {
            Some(h)
        }
    }

    pub(super) fn _unused_ptr(_: *const c_void) {}
}

/// RAII guard that puts the Windows console into raw VT + mouse mode with UTF-8
/// code page (`65001`) and restores the original modes and code pages on [`Drop`].
#[derive(Debug)]
pub struct ConsoleRawGuard {
    #[cfg(windows)]
    stdin_handle: isize,
    #[cfg(windows)]
    stdout_handle: isize,
    #[cfg(windows)]
    orig_in_mode: u32,
    #[cfg(windows)]
    orig_out_mode: u32,
    #[cfg(windows)]
    orig_in_cp: u32,
    #[cfg(windows)]
    orig_out_cp: u32,
}

impl ConsoleRawGuard {
    /// Enters raw console mode, disables QuickEdit, enables VT sequences and
    /// mouse input, and switches input/output code pages to UTF-8 (`65001`).
    pub fn enter() -> io::Result<Self> {
        #[cfg(windows)]
        {
            let stdin_handle = win32::valid_handle(unsafe {
                // SAFETY: `GetStdHandle` is safe to call with `STD_INPUT_HANDLE`.
                win32::GetStdHandle(win32::STD_INPUT_HANDLE)
            })
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "stdin handle unavailable"))?;

            let stdout_handle = win32::valid_handle(unsafe {
                // SAFETY: `GetStdHandle` is safe to call with `STD_OUTPUT_HANDLE`.
                win32::GetStdHandle(win32::STD_OUTPUT_HANDLE)
            })
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "stdout handle unavailable"))?;

            let mut orig_in_mode = 0u32;
            // SAFETY: `stdin_handle` is valid and `orig_in_mode` is writable.
            if unsafe { win32::GetConsoleMode(stdin_handle, &mut orig_in_mode) } == 0 {
                return Err(io::Error::last_os_error());
            }

            let mut orig_out_mode = 0u32;
            // SAFETY: `stdout_handle` is valid and `orig_out_mode` is writable.
            if unsafe { win32::GetConsoleMode(stdout_handle, &mut orig_out_mode) } == 0 {
                return Err(io::Error::last_os_error());
            }

            // SAFETY: Code page query/set APIs take plain u32 values.
            let orig_in_cp = unsafe { win32::GetConsoleCP() };
            // SAFETY: Code page query/set APIs take plain u32 values.
            let orig_out_cp = unsafe { win32::GetConsoleOutputCP() };

            // SAFETY: Setting UTF-8 code page on console.
            unsafe {
                let _ = win32::SetConsoleCP(win32::CP_UTF8);
                let _ = win32::SetConsoleOutputCP(win32::CP_UTF8);
            }

            let new_in_mode = (orig_in_mode
                | win32::ENABLE_VIRTUAL_TERMINAL_INPUT
                | win32::ENABLE_EXTENDED_FLAGS
                | win32::ENABLE_MOUSE_INPUT)
                & !(win32::ENABLE_LINE_INPUT
                    | win32::ENABLE_ECHO_INPUT
                    | win32::ENABLE_PROCESSED_INPUT
                    | win32::ENABLE_QUICK_EDIT_MODE);

            // SAFETY: `stdin_handle` is a valid console input handle.
            if unsafe { win32::SetConsoleMode(stdin_handle, new_in_mode) } == 0 {
                let err = io::Error::last_os_error();
                unsafe {
                    if orig_in_cp != 0 {
                        let _ = win32::SetConsoleCP(orig_in_cp);
                    }
                    if orig_out_cp != 0 {
                        let _ = win32::SetConsoleOutputCP(orig_out_cp);
                    }
                }
                return Err(err);
            }

            let new_out_mode = orig_out_mode | win32::ENABLE_VIRTUAL_TERMINAL_PROCESSING;
            // SAFETY: `stdout_handle` is a valid console output handle.
            if unsafe { win32::SetConsoleMode(stdout_handle, new_out_mode) } == 0 {
                let err = io::Error::last_os_error();
                unsafe {
                    let _ = win32::SetConsoleMode(stdin_handle, orig_in_mode);
                    if orig_in_cp != 0 {
                        let _ = win32::SetConsoleCP(orig_in_cp);
                    }
                    if orig_out_cp != 0 {
                        let _ = win32::SetConsoleOutputCP(orig_out_cp);
                    }
                }
                return Err(err);
            }

            // SAFETY: Flushing stale input events on entry is safe on a valid console handle.
            unsafe {
                let _ = win32::FlushConsoleInputBuffer(stdin_handle);
            }

            Ok(Self {
                stdin_handle,
                stdout_handle,
                orig_in_mode,
                orig_out_mode,
                orig_in_cp,
                orig_out_cp,
            })
        }
        #[cfg(not(windows))]
        {
            Ok(Self {})
        }
    }
}

#[cfg(windows)]
impl Drop for ConsoleRawGuard {
    fn drop(&mut self) {
        // SAFETY: Handles and original modes/codepages were captured in `enter()`.
        unsafe {
            let _ = win32::SetConsoleMode(self.stdin_handle, self.orig_in_mode);
            let _ = win32::SetConsoleMode(self.stdout_handle, self.orig_out_mode);
            if self.orig_in_cp != 0 {
                let _ = win32::SetConsoleCP(self.orig_in_cp);
            }
            if self.orig_out_cp != 0 {
                let _ = win32::SetConsoleOutputCP(self.orig_out_cp);
            }
        }
    }
}

/// Queries the current terminal dimensions `(columns, rows)` via Win32
/// `GetConsoleScreenBufferInfo`, returning `None` when stdout is not a console.
#[must_use]
pub fn query_terminal_size() -> Option<(usize, usize)> {
    #[cfg(windows)]
    {
        let handle = win32::valid_handle(unsafe {
            // SAFETY: `GetStdHandle` is safe with `STD_OUTPUT_HANDLE`.
            win32::GetStdHandle(win32::STD_OUTPUT_HANDLE)
        })?;
        let mut csbi = core::mem::MaybeUninit::<win32::ConsoleScreenBufferInfo>::zeroed();
        // SAFETY: `handle` is valid and `csbi` is writable.
        if unsafe { win32::GetConsoleScreenBufferInfo(handle, csbi.as_mut_ptr()) } == 0 {
            return None;
        }
        // SAFETY: `GetConsoleScreenBufferInfo` succeeded and initialized `csbi`.
        let info = unsafe { csbi.assume_init() };
        let cols = i32::from(info.sr_window.right) - i32::from(info.sr_window.left) + 1;
        let rows = i32::from(info.sr_window.bottom) - i32::from(info.sr_window.top) + 1;
        if cols > 0 && rows > 0 {
            Some((cols as usize, rows as usize))
        } else {
            None
        }
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Reads console input events up to `timeout_ms` milliseconds, translating
/// Win32 `KEY_EVENT` and `MOUSE_EVENT` records into VT/UTF-8 bytes in `buf`.
///
/// Returns `Ok(0)` on timeout or when stdin is not a real Win32 console (e.g.
/// redirected/piped in tests).
pub fn read_console_input_timeout(buf: &mut [u8], timeout_ms: u32) -> io::Result<usize> {
    if buf.is_empty() {
        return Ok(0);
    }

    #[cfg(windows)]
    {
        let Some(handle) = win32::valid_handle(unsafe {
            // SAFETY: `GetStdHandle` is safe with `STD_INPUT_HANDLE`.
            win32::GetStdHandle(win32::STD_INPUT_HANDLE)
        }) else {
            return Ok(0);
        };

        let mut mode = 0u32;
        // SAFETY: `handle` is valid; if it's a pipe/file, `GetConsoleMode` returns 0.
        if unsafe { win32::GetConsoleMode(handle, &mut mode) } == 0 {
            return Ok(0);
        }

        // SAFETY: `handle` is a valid console input handle.
        let wait = unsafe { win32::WaitForSingleObject(handle, timeout_ms) };
        match wait {
            win32::WAIT_OBJECT_0 => {}
            win32::WAIT_TIMEOUT => return Ok(0),
            win32::WAIT_FAILED => return Err(io::Error::last_os_error()),
            _ => return Ok(0),
        }

        let mut written = 0usize;
        let mut scratch = Vec::with_capacity(32);

        loop {
            if written >= buf.len() {
                break;
            }
            // Wait with 0ms after the first record to drain queued records without blocking.
            if written > 0 {
                // SAFETY: `handle` is a valid console input handle.
                if unsafe { win32::WaitForSingleObject(handle, 0) } != win32::WAIT_OBJECT_0 {
                    break;
                }
                if buf.len() - written < 16 {
                    break;
                }
            }

            let mut rec = core::mem::MaybeUninit::<win32::InputRecord>::zeroed();
            let mut count = 0u32;
            // SAFETY: `handle` is valid and `rec` holds space for 1 `InputRecord`.
            if unsafe { win32::ReadConsoleInputW(handle, rec.as_mut_ptr(), 1, &mut count) } == 0 {
                if written > 0 {
                    break;
                }
                return Err(io::Error::last_os_error());
            }
            if count == 0 {
                break;
            }
            // SAFETY: `ReadConsoleInputW` initialized `rec` when `count == 1`.
            let rec_init = unsafe { rec.assume_init() };
            scratch.clear();
            translate_input_record(&rec_init, &mut scratch);
            if scratch.is_empty() {
                continue;
            }
            let to_copy = scratch.len().min(buf.len() - written);
            buf[written..written + to_copy].copy_from_slice(&scratch[..to_copy]);
            written += to_copy;
        }

        Ok(written)
    }
    #[cfg(not(windows))]
    {
        let _ = timeout_ms;
        Ok(0)
    }
}

#[cfg(any(windows, test))]
const KEY_EVENT_TYPE: u16 = 0x0001;
#[cfg(any(windows, test))]
const MOUSE_EVENT_TYPE: u16 = 0x0002;

#[cfg(any(windows, test))]
const LEFT_CTRL_PRESSED: u32 = 0x0008;
#[cfg(any(windows, test))]
const RIGHT_CTRL_PRESSED: u32 = 0x0004;
#[cfg(any(windows, test))]
const MOUSE_WHEELED: u32 = 0x0004;
#[cfg(any(windows, test))]
const FROM_LEFT_1ST_BUTTON_PRESSED: u32 = 0x0001;
#[cfg(any(windows, test))]
const RIGHTMOST_BUTTON_PRESSED: u32 = 0x0002;
#[cfg(any(windows, test))]
const FROM_LEFT_2ND_BUTTON_PRESSED: u32 = 0x0004;

#[cfg(any(windows, test))]
fn translate_key_event(
    b_key_down: i32,
    w_virtual_key_code: u16,
    u_char: u16,
    dw_control_key_state: u32,
    out: &mut Vec<u8>,
) {
    if b_key_down == 0 {
        return;
    }

    let ctrl = (dw_control_key_state & (LEFT_CTRL_PRESSED | RIGHT_CTRL_PRESSED)) != 0;

    if ctrl && w_virtual_key_code == b'C' as u16 {
        out.push(0x03);
        return;
    }

    if u_char != 0 {
        if let Some(ch) = char::from_u32(u32::from(u_char)) {
            let mut utf8 = [0u8; 4];
            let encoded = ch.encode_utf8(&mut utf8);
            out.extend_from_slice(encoded.as_bytes());
            return;
        }
    }

    let seq: Option<&[u8]> = match w_virtual_key_code {
        0x08 => Some(b"\x7f"),
        0x09 => Some(b"\t"),
        0x0D => Some(b"\r"),
        0x1B => Some(b"\x1b"),
        0x21 => Some(b"\x1b[5~"),
        0x22 => Some(b"\x1b[6~"),
        0x23 => Some(b"\x1b[F"),
        0x24 => Some(b"\x1b[H"),
        0x25 => Some(b"\x1b[D"),
        0x26 => Some(b"\x1b[A"),
        0x27 => Some(b"\x1b[C"),
        0x28 => Some(b"\x1b[B"),
        0x2E => Some(b"\x1b[3~"),
        _ => None,
    };
    if let Some(bytes) = seq {
        out.extend_from_slice(bytes);
    }
}

#[cfg(any(windows, test))]
fn translate_mouse_event(
    x: i16,
    y: i16,
    dw_button_state: u32,
    dw_event_flags: u32,
    out: &mut Vec<u8>,
) {
    use core::fmt::Write as _;

    let col = i32::from(x).saturating_add(1).max(1);
    let row = i32::from(y).saturating_add(1).max(1);

    if (dw_event_flags & MOUSE_WHEELED) != 0 {
        let delta = (dw_button_state >> 16) as i16;
        let button = if delta > 0 { 64 } else { 65 };
        let mut s = String::new();
        let _ = write!(s, "\x1b[<{button};{col};{row}M");
        out.extend_from_slice(s.as_bytes());
        return;
    }

    if dw_event_flags == 0 {
        let (button, suffix) = if (dw_button_state & FROM_LEFT_1ST_BUTTON_PRESSED) != 0 {
            (0, 'M')
        } else if (dw_button_state & RIGHTMOST_BUTTON_PRESSED) != 0 {
            (2, 'M')
        } else if (dw_button_state & FROM_LEFT_2ND_BUTTON_PRESSED) != 0 {
            (1, 'M')
        } else {
            (0, 'm')
        };
        let mut s = String::new();
        let _ = write!(s, "\x1b[<{button};{col};{row}{suffix}");
        out.extend_from_slice(s.as_bytes());
    }
}

#[cfg(windows)]
fn translate_input_record(rec: &win32::InputRecord, out: &mut Vec<u8>) {
    match rec.event_type {
        KEY_EVENT_TYPE => {
            // SAFETY: `event_type == KEY_EVENT_TYPE` selects `key_event`.
            let k = unsafe { rec.event.key_event };
            translate_key_event(
                k.b_key_down,
                k.w_virtual_key_code,
                k.u_char,
                k.dw_control_key_state,
                out,
            );
        }
        MOUSE_EVENT_TYPE => {
            // SAFETY: `event_type == MOUSE_EVENT_TYPE` selects `mouse_event`.
            let m = unsafe { rec.event.mouse_event };
            translate_mouse_event(
                m.dw_mouse_position.x,
                m.dw_mouse_position.y,
                m.dw_button_state,
                m.dw_event_flags,
                out,
            );
        }
        _ => {}
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn translate_key_events_ascii_utf8_ctrl_c_and_arrows() {
        let mut out = Vec::new();
        translate_key_event(1, b'A' as u16, u16::from(b'a'), 0, &mut out);
        assert_eq!(out, b"a");

        out.clear();
        translate_key_event(1, 0, 'é' as u16, 0, &mut out);
        assert_eq!(out, "é".as_bytes());

        out.clear();
        translate_key_event(1, b'C' as u16, 0, LEFT_CTRL_PRESSED, &mut out);
        assert_eq!(out, &[0x03]);

        out.clear();
        translate_key_event(1, 0x26, 0, 0, &mut out);
        translate_key_event(1, 0x28, 0, 0, &mut out);
        translate_key_event(1, 0x25, 0, 0, &mut out);
        translate_key_event(1, 0x27, 0, 0, &mut out);
        assert_eq!(out, b"\x1b[A\x1b[B\x1b[D\x1b[C");

        // Key-up events are ignored.
        out.clear();
        translate_key_event(0, b'A' as u16, u16::from(b'a'), 0, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn translate_mouse_events_sgr_scroll_and_click() {
        let mut out = Vec::new();
        // Scroll up at (9, 4) -> 1-based (10, 5)
        translate_mouse_event(9, 4, 120 << 16, MOUSE_WHEELED, &mut out);
        assert_eq!(out, b"\x1b[<64;10;5M");

        // Scroll down
        out.clear();
        translate_mouse_event(0, 0, ((-120i16) as u16 as u32) << 16, MOUSE_WHEELED, &mut out);
        assert_eq!(out, b"\x1b[<65;1;1M");

        // Left press & release
        out.clear();
        translate_mouse_event(3, 7, FROM_LEFT_1ST_BUTTON_PRESSED, 0, &mut out);
        translate_mouse_event(3, 7, 0, 0, &mut out);
        assert_eq!(out, b"\x1b[<0;4;8M\x1b[<0;4;8m");
    }

    #[test]
    fn query_terminal_size_and_read_timeout_do_not_panic() {
        let _ = query_terminal_size();
        let mut buf = [0u8; 32];
        let n = read_console_input_timeout(&mut buf, 1).unwrap();
        assert!(n <= buf.len());
    }
}
