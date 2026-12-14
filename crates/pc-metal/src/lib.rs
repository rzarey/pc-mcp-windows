#![deny(unsafe_code)]

//! Bare-metal OS syscall, event-loop reactor, console, and AVX2 SIMD kernels for `pc`.
//!
//! All `unsafe` code is isolated inside the submodules [`console`], [`epoll_rt`],
//! [`simd_fs`], [`simd_json`], and the Windows CSPRNG FFI helper, exposing safe
//! RAII wrappers and runtime-dispatched SIMD primitives with zero external
//! runtime dependencies.

pub mod console;
pub mod epoll_rt;
pub mod simd_fs;
pub mod simd_json;

pub use console::{ConsoleRawGuard, query_terminal_size, read_console_input_timeout};
pub use epoll_rt::{
    EventFd, install_shutdown_signal_handler, read_child_pipes_bounded,
    wait_tcp_accept_or_shutdown,
};
#[cfg(unix)]
pub use epoll_rt::{EpollEvent, EpollReactor, poll_two_fds, set_nonblocking};
pub use simd_fs::{
    FastDirEntry, InotifyWatcher, MmapFile, MmapSlice, SafeDir, SafeMetadata, contains_nul,
    contains_subslice, contains_subslice_ascii_nocase, count_newlines, file_nlink,
    find_all_subslice, find_all_subslice_ascii_nocase, find_all_subslice_positions,
    intersect_bitsets_inplace, line_bounds_at, map_file_readonly, read_dir_fast,
};
pub use simd_json::{fast_extract_jsonrpc_method, scan_structural_positions};

#[cfg(windows)]
mod win_csprng {
    #![allow(unsafe_code)]

    use core::ffi::c_void;
    use std::io;

    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;

    #[link(name = "bcrypt")]
    unsafe extern "system" {
        fn BCryptGenRandom(
            h_algorithm: *mut c_void,
            pb_buffer: *mut u8,
            cb_buffer: u32,
            dw_flags: u32,
        ) -> i32;
    }

    pub(super) fn fill(buf: &mut [u8]) -> io::Result<()> {
        for chunk in buf.chunks_mut(u32::MAX as usize) {
            let len = u32::try_from(chunk.len()).unwrap_or(u32::MAX);
            // SAFETY: `chunk` is a valid mutable slice of `len` bytes and
            // `BCRYPT_USE_SYSTEM_PREFERRED_RNG` requires no algorithm handle.
            let status = unsafe {
                BCryptGenRandom(
                    core::ptr::null_mut(),
                    chunk.as_mut_ptr(),
                    len,
                    BCRYPT_USE_SYSTEM_PREFERRED_RNG,
                )
            };
            if status < 0 {
                return Err(io::Error::other(format!(
                    "BCryptGenRandom failed with NTSTATUS 0x{:08x}",
                    status as u32
                )));
            }
        }
        Ok(())
    }
}

/// Fills `buf` with cryptographically secure random bytes from the OS CSPRNG
/// (`BCryptGenRandom` on Windows, `/dev/urandom` on Unix).
pub fn csprng_fill(buf: &mut [u8]) -> std::io::Result<()> {
    if buf.is_empty() {
        return Ok(());
    }
    #[cfg(windows)]
    {
        win_csprng::fill(buf)
    }
    #[cfg(unix)]
    {
        use std::io::Read as _;
        let mut file = std::fs::File::open("/dev/urandom")?;
        file.read_exact(buf)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn csprng_fill_fills_nonzero_entropy_and_handles_empty() {
        csprng_fill(&mut []).unwrap();

        let mut a = [0u8; 32];
        let mut b = [0u8; 32];
        csprng_fill(&mut a).unwrap();
        csprng_fill(&mut b).unwrap();

        assert_ne!(a, [0u8; 32]);
        assert_ne!(b, [0u8; 32]);
        assert_ne!(a, b);
    }
}
