#![allow(unsafe_code)]

//! Bare-metal OS event-loop, shutdown signal, and bounded pipe-reader
//! primitives with RAII handle/descriptor management.

use std::io::{self, Read};
use std::net::TcpListener;
#[cfg(unix)]
use std::os::unix::io::{AsRawFd, RawFd};
#[cfg(windows)]
use std::os::windows::io::AsRawSocket;
use std::process::{ChildStderr, ChildStdout};
#[cfg(unix)]
use std::sync::atomic::AtomicI32;
#[cfg(windows)]
use std::sync::atomic::{AtomicIsize, AtomicU64};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

#[cfg(unix)]
mod unix_rt {
    use super::*;

    /// Global wake-up `eventfd` written from the async-signal-safe shutdown handler.
    static SHUTDOWN_WAKE_FD: AtomicI32 = AtomicI32::new(-1);

    /// Async-signal-safe `SIGINT`/`SIGTERM` handler.
    extern "C" fn shutdown_signal_handler(_sig: libc::c_int) {
        let fd = SHUTDOWN_WAKE_FD.load(Ordering::Relaxed);
        if fd >= 0 {
            let val: u64 = 1;
            // SAFETY: `libc::write` is async-signal-safe (POSIX signal-safety(7)).
            // `val` is a valid 8-byte stack value; any error (e.g. EAGAIN) is ignored.
            unsafe {
                let _ = libc::write(
                    fd,
                    (&val as *const u64).cast::<libc::c_void>(),
                    core::mem::size_of::<u64>(),
                );
            }
        }
    }

    /// Installs an async-signal-safe `SIGINT` and `SIGTERM` handler that writes
    /// `1u64` to `wake_fd` (typically an [`EventFd`] registered with an
    /// [`EpollReactor`]) so the reactor wakes immediately on shutdown signals.
    pub fn install_shutdown_signal_handler(wake_fd: RawFd) -> io::Result<()> {
        SHUTDOWN_WAKE_FD.store(wake_fd, Ordering::Release);

        // SAFETY: Zero-initialized `libc::sigaction` is valid prior to populating
        // `sa_sigaction`, `sa_flags`, and `sa_mask`.
        let mut sa: libc::sigaction = unsafe { core::mem::zeroed() };
        sa.sa_sigaction = shutdown_signal_handler as *const () as usize;
        sa.sa_flags = libc::SA_RESTART;
        // SAFETY: `sa.sa_mask` is a valid writable `sigset_t`.
        unsafe {
            libc::sigemptyset(&mut sa.sa_mask);
        }

        for sig in [libc::SIGINT, libc::SIGTERM] {
            // SAFETY: `sa` points to a valid `libc::sigaction` with an async-signal-safe
            // `extern "C"` handler function.
            let ret = unsafe { libc::sigaction(sig, &sa, core::ptr::null_mut()) };
            if ret < 0 {
                return Err(io::Error::last_os_error());
            }
        }

        Ok(())
    }
}

#[cfg(unix)]
pub use unix_rt::install_shutdown_signal_handler;

#[cfg(windows)]
mod win32 {
    pub(super) const WAIT_OBJECT_0: u32 = 0x0000_0000;
    pub(super) const WAIT_TIMEOUT: u32 = 0x0000_0102;
    pub(super) const WAIT_FAILED: u32 = 0xFFFF_FFFF;

    pub(super) const CTRL_C_EVENT: u32 = 0;
    pub(super) const CTRL_BREAK_EVENT: u32 = 1;
    pub(super) const CTRL_CLOSE_EVENT: u32 = 2;

    pub(super) const FD_ACCEPT: i32 = 0x08;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub(super) fn CreateEventW(
            lp_event_attributes: *mut core::ffi::c_void,
            b_manual_reset: i32,
            b_initial_state: i32,
            lp_name: *const u16,
        ) -> isize;
        pub(super) fn SetEvent(h_event: isize) -> i32;
        pub(super) fn ResetEvent(h_event: isize) -> i32;
        pub(super) fn CloseHandle(h_object: isize) -> i32;
        pub(super) fn WaitForMultipleObjects(
            n_count: u32,
            lp_handles: *const isize,
            b_wait_all: i32,
            dw_milliseconds: u32,
        ) -> u32;
        pub(super) fn SetConsoleCtrlHandler(
            handler_routine: Option<unsafe extern "system" fn(u32) -> i32>,
            add: i32,
        ) -> i32;
    }

    #[link(name = "ws2_32")]
    unsafe extern "system" {
        pub(super) fn WSACreateEvent() -> isize;
        pub(super) fn WSACloseEvent(h_event: isize) -> i32;
        pub(super) fn WSAEventSelect(s: usize, h_event_object: isize, l_network_events: i32)
            -> i32;
        pub(super) fn WSAGetLastError() -> i32;
    }
}

#[cfg(windows)]
static SHUTDOWN_WAKE_HANDLE: AtomicIsize = AtomicIsize::new(0);

#[cfg(windows)]
unsafe extern "system" fn console_ctrl_handler(ctrl_type: u32) -> i32 {
    match ctrl_type {
        win32::CTRL_C_EVENT | win32::CTRL_BREAK_EVENT | win32::CTRL_CLOSE_EVENT => {
            let handle = SHUTDOWN_WAKE_HANDLE.load(Ordering::Acquire);
            if handle != 0 {
                // SAFETY: `handle` was registered from a live `EventFd`.
                unsafe {
                    let _ = win32::SetEvent(handle);
                }
            }
            1
        }
        _ => 0,
    }
}

/// Installs a Win32 `SetConsoleCtrlHandler` callback for `Ctrl+C`, `Ctrl+Break`,
/// and `Ctrl+Close` that signals `event`.
#[cfg(windows)]
pub fn install_shutdown_signal_handler(event: &EventFd) -> io::Result<()> {
    SHUTDOWN_WAKE_HANDLE.store(event.raw_handle(), Ordering::Release);
    // SAFETY: `console_ctrl_handler` is a valid `extern "system"` callback.
    let ok = unsafe { win32::SetConsoleCtrlHandler(Some(console_ctrl_handler), 1) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// RAII wrapper over a Linux non-blocking `eventfd` or a Windows manual-reset Win32 Event.
#[derive(Debug)]
pub struct EventFd {
    #[cfg(unix)]
    fd: RawFd,
    #[cfg(windows)]
    handle: isize,
    #[cfg(windows)]
    counter: AtomicU64,
}

impl EventFd {
    /// Creates a new `EventFd` initialized to `0`.
    pub fn new() -> io::Result<Self> {
        #[cfg(target_os = "linux")]
        {
            // SAFETY: `eventfd` with `EFD_NONBLOCK | EFD_CLOEXEC` is a standard Linux syscall.
            let fd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self { fd })
        }
        #[cfg(windows)]
        {
            // SAFETY: Creating an unnamed manual-reset, initially non-signaled Win32 event.
            let handle = unsafe { win32::CreateEventW(core::ptr::null_mut(), 1, 0, core::ptr::null()) };
            if handle == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self {
                handle,
                counter: AtomicU64::new(0),
            })
        }
        #[cfg(all(not(target_os = "linux"), not(windows)))]
        {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "EventFd requires Linux or Windows",
            ))
        }
    }

    /// Increments the event counter by `1`, waking any waiters.
    pub fn signal(&self) -> io::Result<()> {
        #[cfg(unix)]
        {
            let val: u64 = 1;
            loop {
                // SAFETY: `self.fd` is an open eventfd and `val` is a valid 8-byte buffer.
                let ret = unsafe {
                    libc::write(
                        self.fd,
                        (&val as *const u64).cast::<libc::c_void>(),
                        core::mem::size_of::<u64>(),
                    )
                };
                if ret < 0 {
                    let err = io::Error::last_os_error();
                    if err.kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    if err.kind() == io::ErrorKind::WouldBlock {
                        return Ok(());
                    }
                    return Err(err);
                }
                if ret as usize != core::mem::size_of::<u64>() {
                    return Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "short write to eventfd",
                    ));
                }
                return Ok(());
            }
        }
        #[cfg(windows)]
        {
            self.counter.fetch_add(1, Ordering::Release);
            // SAFETY: `self.handle` is a valid Win32 event handle.
            if unsafe { win32::SetEvent(self.handle) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
    }

    /// Drains the accumulated counter without blocking.
    ///
    /// Returns `Ok(0)` if the counter is currently zero.
    pub fn drain(&self) -> io::Result<u64> {
        #[cfg(unix)]
        {
            let mut val: u64 = 0;
            loop {
                // SAFETY: `self.fd` is an open non-blocking eventfd and `val` is a valid 8-byte buffer.
                let ret = unsafe {
                    libc::read(
                        self.fd,
                        (&mut val as *mut u64).cast::<libc::c_void>(),
                        core::mem::size_of::<u64>(),
                    )
                };
                if ret < 0 {
                    let err = io::Error::last_os_error();
                    if err.kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    if err.kind() == io::ErrorKind::WouldBlock {
                        return Ok(0);
                    }
                    return Err(err);
                }
                if ret as usize != core::mem::size_of::<u64>() {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "short read from eventfd",
                    ));
                }
                return Ok(val);
            }
        }
        #[cfg(windows)]
        {
            let prev = self.counter.swap(0, Ordering::AcqRel);
            let os_signaled = prev == 0
                // SAFETY: `self.handle` is a valid Win32 manual-reset event handle; zero-timeout polls state.
                && unsafe { win32::WaitForMultipleObjects(1, &self.handle, 0, 0) == win32::WAIT_OBJECT_0 };
            // SAFETY: `self.handle` is a valid Win32 manual-reset event handle.
            if unsafe { win32::ResetEvent(self.handle) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(if os_signaled { 1 } else { prev })
        }
    }

    /// Returns the underlying raw file descriptor on Unix.
    #[cfg(unix)]
    #[inline]
    #[must_use]
    pub fn as_raw_fd(&self) -> RawFd {
        self.fd
    }

    /// Returns `true` if this event is currently signaled (either via [`Self::signal`]
    /// or via the console control handler calling `SetEvent`) without draining it.
    #[cfg(windows)]
    #[must_use]
    pub fn is_signaled(&self) -> bool {
        if self.counter.load(Ordering::Acquire) > 0 {
            return true;
        }
        // SAFETY: `self.handle` is a valid Win32 manual-reset event handle; zero-timeout polls state.
        unsafe { win32::WaitForMultipleObjects(1, &self.handle, 0, 0) == win32::WAIT_OBJECT_0 }
    }

    /// Returns the underlying Win32 `HANDLE` on Windows.
    #[cfg(windows)]
    #[inline]
    #[must_use]
    pub fn raw_handle(&self) -> isize {
        self.handle
    }
}

impl Drop for EventFd {
    fn drop(&mut self) {
        #[cfg(unix)]
        if self.fd >= 0 {
            // SAFETY: `self.fd` is exclusively owned by this `EventFd` and closed once.
            unsafe {
                let _ = libc::close(self.fd);
            }
        }
        #[cfg(windows)]
        if self.handle != 0 {
            let _ = SHUTDOWN_WAKE_HANDLE.compare_exchange(
                self.handle,
                0,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
            // SAFETY: `self.handle` is exclusively owned by this `EventFd` and closed once.
            unsafe {
                let _ = win32::CloseHandle(self.handle);
            }
        }
    }
}

/// Waits up to `timeout_ms` milliseconds for `listener` to have a pending TCP
/// connection or for `shutdown` to be signaled.
///
/// Returns `Ok(true)` if `listener` is ready to accept, or `Ok(false)` if
/// `shutdown` was signaled or the timeout elapsed.
pub fn wait_tcp_accept_or_shutdown(
    listener: &TcpListener,
    shutdown: &EventFd,
    timeout_ms: u32,
) -> io::Result<bool> {
    #[cfg(windows)]
    {
        struct WsaEventGuard(isize);
        impl Drop for WsaEventGuard {
            fn drop(&mut self) {
                if self.0 != 0 {
                    // SAFETY: `self.0` was returned by `WSACreateEvent`.
                    unsafe {
                        let _ = win32::WSACloseEvent(self.0);
                    }
                }
            }
        }

        // SAFETY: `WSACreateEvent` takes no arguments.
        let accept_event = unsafe { win32::WSACreateEvent() };
        if accept_event == 0 {
            // SAFETY: `WSAGetLastError` reads thread-local Winsock error.
            let code = unsafe { win32::WSAGetLastError() };
            return Err(io::Error::from_raw_os_error(code));
        }
        let _guard = WsaEventGuard(accept_event);

        let sock = listener.as_raw_socket() as usize;
        // SAFETY: `sock` is a valid TCP listener socket and `accept_event` is a valid WSAEVENT.
        if unsafe { win32::WSAEventSelect(sock, accept_event, win32::FD_ACCEPT) } != 0 {
            // SAFETY: `WSAGetLastError` reads thread-local Winsock error.
            let code = unsafe { win32::WSAGetLastError() };
            return Err(io::Error::from_raw_os_error(code));
        }

        let handles = [shutdown.raw_handle(), accept_event];
        // SAFETY: `handles` holds 2 valid Win32 event handles.
        let wait = unsafe { win32::WaitForMultipleObjects(2, handles.as_ptr(), 0, timeout_ms) };

        // Disassociate WSA event before closing it.
        // SAFETY: `sock` is a valid TCP listener socket.
        unsafe {
            let _ = win32::WSAEventSelect(sock, 0, 0);
        }

        match wait {
            win32::WAIT_OBJECT_0 | win32::WAIT_TIMEOUT => Ok(false),
            x if x == win32::WAIT_OBJECT_0 + 1 => Ok(true),
            win32::WAIT_FAILED => Err(io::Error::last_os_error()),
            _ => Ok(false),
        }
    }
    #[cfg(unix)]
    {
        let timeout_i32 = i32::try_from(timeout_ms).unwrap_or(i32::MAX);
        let (listener_ready, shutdown_ready) = poll_two_fds(
            Some(listener.as_raw_fd()),
            Some(shutdown.as_raw_fd()),
            timeout_i32,
        )?;
        if shutdown_ready {
            Ok(false)
        } else {
            Ok(listener_ready)
        }
    }
}

/// Reads `stdout` and `stderr` pipes from a child process concurrently within
/// `timeout`, capping each buffer at `max_bytes`.
///
/// Returns `(stdout_bytes, stderr_bytes, timed_out)`.
pub fn read_child_pipes_bounded(
    stdout: Option<ChildStdout>,
    stderr: Option<ChildStderr>,
    max_bytes: usize,
    timeout: Duration,
) -> io::Result<(Vec<u8>, Vec<u8>, bool)> {
    #[cfg(unix)]
    {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let mut out_pipe = stdout;
        let mut err_pipe = stderr;

        if let Some(ref p) = out_pipe {
            set_nonblocking(p.as_raw_fd(), true)?;
        }
        if let Some(ref p) = err_pipe {
            set_nonblocking(p.as_raw_fd(), true)?;
        }

        let deadline = Instant::now() + timeout;
        let mut scratch = [0u8; 4096];

        while out_pipe.is_some() || err_pipe.is_some() {
            let now = Instant::now();
            if now >= deadline {
                return Ok((out, err, true));
            }
            let remaining_ms = deadline
                .saturating_duration_since(now)
                .as_millis()
                .min(i32::MAX as u128) as i32;

            let (r_out, r_err) = poll_two_fds(
                out_pipe.as_ref().map(AsRawFd::as_raw_fd),
                err_pipe.as_ref().map(AsRawFd::as_raw_fd),
                remaining_ms.max(1),
            )?;

            if !r_out && !r_err {
                if Instant::now() >= deadline {
                    return Ok((out, err, true));
                }
                continue;
            }

            if r_out {
                if let Some(ref mut p) = out_pipe {
                    let eof = drain_nonblocking_pipe(p, &mut out, max_bytes, &mut scratch)?;
                    if eof {
                        out_pipe = None;
                    }
                }
            }
            if r_err {
                if let Some(ref mut p) = err_pipe {
                    let eof = drain_nonblocking_pipe(p, &mut err, max_bytes, &mut scratch)?;
                    if eof {
                        err_pipe = None;
                    }
                }
            }
        }

        Ok((out, err, false))
    }
    #[cfg(windows)]
    {
        enum PipeMsg {
            OutChunk(Vec<u8>),
            ErrChunk(Vec<u8>),
            OutDone,
            ErrDone,
        }

        let (tx, rx) = std::sync::mpsc::channel::<PipeMsg>();
        let mut pending = 0usize;

        if let Some(mut p) = stdout {
            pending += 1;
            let tx_out = tx.clone();
            let _ = std::thread::Builder::new()
                .name("pc-pipe-out".into())
                .spawn(move || {
                    let mut buf = [0u8; 4096];
                    loop {
                        match p.read(&mut buf) {
                            Ok(0) | Err(_) => {
                                let _ = tx_out.send(PipeMsg::OutDone);
                                break;
                            }
                            Ok(n) => {
                                if tx_out.send(PipeMsg::OutChunk(buf[..n].to_vec())).is_err() {
                                    break;
                                }
                            }
                        }
                    }
                });
        }

        if let Some(mut p) = stderr {
            pending += 1;
            let tx_err = tx.clone();
            let _ = std::thread::Builder::new()
                .name("pc-pipe-err".into())
                .spawn(move || {
                    let mut buf = [0u8; 4096];
                    loop {
                        match p.read(&mut buf) {
                            Ok(0) | Err(_) => {
                                let _ = tx_err.send(PipeMsg::ErrDone);
                                break;
                            }
                            Ok(n) => {
                                if tx_err.send(PipeMsg::ErrChunk(buf[..n].to_vec())).is_err() {
                                    break;
                                }
                            }
                        }
                    }
                });
        }
        drop(tx);

        let mut out = Vec::new();
        let mut err = Vec::new();
        let deadline = Instant::now() + timeout;

        while pending > 0 {
            let now = Instant::now();
            if now >= deadline {
                return Ok((out, err, true));
            }
            let wait = deadline.saturating_duration_since(now);
            match rx.recv_timeout(wait) {
                Ok(PipeMsg::OutChunk(chunk)) => append_bounded(&mut out, &chunk, max_bytes),
                Ok(PipeMsg::ErrChunk(chunk)) => append_bounded(&mut err, &chunk, max_bytes),
                Ok(PipeMsg::OutDone | PipeMsg::ErrDone) => pending = pending.saturating_sub(1),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => return Ok((out, err, true)),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }

        Ok((out, err, false))
    }
}

fn append_bounded(dst: &mut Vec<u8>, chunk: &[u8], max_bytes: usize) {
    if dst.len() >= max_bytes {
        return;
    }
    let take = chunk.len().min(max_bytes - dst.len());
    dst.extend_from_slice(&chunk[..take]);
}

#[cfg(unix)]
fn drain_nonblocking_pipe<R: Read>(
    reader: &mut R,
    dst: &mut Vec<u8>,
    max_bytes: usize,
    scratch: &mut [u8],
) -> io::Result<bool> {
    loop {
        match reader.read(scratch) {
            Ok(0) => return Ok(true),
            Ok(n) => append_bounded(dst, &scratch[..n], max_bytes),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(false),
            Err(e) => return Err(e),
        }
    }
}

/// A single readiness notification returned by [`EpollReactor::wait`].
#[cfg(unix)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EpollEvent {
    pub token: u64,
    pub events: u32,
}

/// RAII wrapper over a Linux `epoll` instance created with `EPOLL_CLOEXEC`.
#[cfg(unix)]
#[derive(Debug)]
pub struct EpollReactor {
    fd: RawFd,
}

#[cfg(unix)]
impl EpollReactor {
    /// Readiness flag indicating the descriptor is readable (`EPOLLIN`).
    #[cfg(target_os = "linux")]
    pub const READABLE: u32 = libc::EPOLLIN as u32;
    /// Readiness flag indicating the descriptor is readable.
    #[cfg(not(target_os = "linux"))]
    pub const READABLE: u32 = 0x001;

    /// Readiness flag indicating the descriptor is writable (`EPOLLOUT`).
    #[cfg(target_os = "linux")]
    pub const WRITABLE: u32 = libc::EPOLLOUT as u32;
    /// Readiness flag indicating the descriptor is writable.
    #[cfg(not(target_os = "linux"))]
    pub const WRITABLE: u32 = 0x004;

    /// Creates a new `epoll` reactor with `EPOLL_CLOEXEC`.
    pub fn new() -> io::Result<Self> {
        #[cfg(target_os = "linux")]
        {
            // SAFETY: `epoll_create1(EPOLL_CLOEXEC)` is a standard Linux syscall.
            let fd = unsafe { libc::epoll_create1(libc::EPOLL_CLOEXEC) };
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self { fd })
        }
        #[cfg(not(target_os = "linux"))]
        {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "EpollReactor requires Linux",
            ))
        }
    }

    /// Registers `fd` with the reactor using `token` and `events` mask.
    pub fn add(&self, fd: RawFd, token: u64, events: u32) -> io::Result<()> {
        #[cfg(target_os = "linux")]
        {
            let mut ev = libc::epoll_event { events, u64: token };
            // SAFETY: `self.fd` is an open epoll fd and `ev` is a valid `epoll_event`.
            let ret = unsafe { libc::epoll_ctl(self.fd, libc::EPOLL_CTL_ADD, fd, &mut ev) };
            if ret < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (fd, token, events);
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "EpollReactor requires Linux",
            ))
        }
    }

    /// Unregisters `fd` from the reactor.
    pub fn del(&self, fd: RawFd) -> io::Result<()> {
        #[cfg(target_os = "linux")]
        {
            // SAFETY: `self.fd` is an open epoll fd; Linux >= 2.6.9 allows NULL for `EPOLL_CTL_DEL`.
            let ret =
                unsafe { libc::epoll_ctl(self.fd, libc::EPOLL_CTL_DEL, fd, core::ptr::null_mut()) };
            if ret < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = fd;
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "EpollReactor requires Linux",
            ))
        }
    }

    /// Waits up to `timeout_ms` milliseconds for readiness events, retrying
    /// transparently on `EINTR`.
    pub fn wait(&self, out: &mut Vec<EpollEvent>, timeout_ms: i32) -> io::Result<usize> {
        out.clear();
        #[cfg(target_os = "linux")]
        {
            let mut raw = [libc::epoll_event { events: 0, u64: 0 }; 64];
            let n = loop {
                // SAFETY: `self.fd` is an open epoll fd and `raw` has space for 64 events.
                let ret = unsafe {
                    libc::epoll_wait(
                        self.fd,
                        raw.as_mut_ptr(),
                        raw.len() as libc::c_int,
                        timeout_ms,
                    )
                };
                if ret < 0 {
                    let err = io::Error::last_os_error();
                    if err.kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    return Err(err);
                }
                break ret as usize;
            };

            out.reserve(n);
            for ev in &raw[..n] {
                let token = ev.u64;
                let events = ev.events;
                out.push(EpollEvent { token, events });
            }
            Ok(n)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = timeout_ms;
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "EpollReactor requires Linux",
            ))
        }
    }
}

#[cfg(unix)]
impl Drop for EpollReactor {
    fn drop(&mut self) {
        if self.fd >= 0 {
            // SAFETY: `self.fd` is exclusively owned by this `EpollReactor` and closed once.
            unsafe {
                let _ = libc::close(self.fd);
            }
        }
    }
}

/// Sets or clears `O_NONBLOCK` on `fd` via `fcntl(F_GETFL)` / `fcntl(F_SETFL)`.
#[cfg(unix)]
pub fn set_nonblocking(fd: RawFd, nonblocking: bool) -> io::Result<()> {
    // SAFETY: `fcntl(fd, F_GETFL)` reads status flags without mutating memory.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 {
        return Err(io::Error::last_os_error());
    }
    let new_flags = if nonblocking {
        flags | libc::O_NONBLOCK
    } else {
        flags & !libc::O_NONBLOCK
    };
    // SAFETY: `fcntl(fd, F_SETFL, new_flags)` updates only the descriptor status flags.
    let ret = unsafe { libc::fcntl(fd, libc::F_SETFL, new_flags) };
    if ret < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Polls up to two optional file descriptors for readability or hangup/error
/// (`POLLIN | POLLHUP | POLLERR`) with a millisecond timeout, retrying on `EINTR`.
///
/// Returns `(fd1_ready_or_hup, fd2_ready_or_hup)`.
#[cfg(unix)]
pub fn poll_two_fds(
    fd1: Option<RawFd>,
    fd2: Option<RawFd>,
    timeout_ms: i32,
) -> io::Result<(bool, bool)> {
    if fd1.is_none() && fd2.is_none() {
        return Ok((false, false));
    }

    let mut pfds = [
        libc::pollfd {
            fd: fd1.unwrap_or(-1),
            events: if fd1.is_some() { libc::POLLIN } else { 0 },
            revents: 0,
        },
        libc::pollfd {
            fd: fd2.unwrap_or(-1),
            events: if fd2.is_some() { libc::POLLIN } else { 0 },
            revents: 0,
        },
    ];

    loop {
        // SAFETY: `pfds` is a valid 2-element `libc::pollfd` array.
        let ret = unsafe { libc::poll(pfds.as_mut_ptr(), 2, timeout_ms) };
        if ret < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        if ret == 0 {
            return Ok((false, false));
        }
        const READY_MASK: libc::c_short = libc::POLLIN | libc::POLLHUP | libc::POLLERR;
        let r1 = fd1.is_some() && (pfds[0].revents & READY_MASK) != 0;
        let r2 = fd2.is_some() && (pfds[1].revents & READY_MASK) != 0;
        return Ok((r1, r2));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[cfg(unix)]
    struct PipeGuard {
        read_fd: RawFd,
        write_fd: RawFd,
    }

    #[cfg(unix)]
    impl PipeGuard {
        fn new() -> io::Result<Self> {
            let mut fds = [-1 as RawFd; 2];
            // SAFETY: `fds` is a valid 2-element `c_int` array.
            let ret = unsafe { libc::pipe(fds.as_mut_ptr()) };
            if ret < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self {
                read_fd: fds[0],
                write_fd: fds[1],
            })
        }

        fn write_byte(&self, b: u8) -> io::Result<()> {
            // SAFETY: `self.write_fd` is an open pipe write end.
            let ret = unsafe { libc::write(self.write_fd, (&b as *const u8).cast(), 1) };
            if ret != 1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }

        fn close_write(&mut self) {
            if self.write_fd >= 0 {
                // SAFETY: Closing owned write fd once.
                unsafe {
                    let _ = libc::close(self.write_fd);
                }
                self.write_fd = -1;
            }
        }
    }

    #[cfg(unix)]
    impl Drop for PipeGuard {
        fn drop(&mut self) {
            if self.read_fd >= 0 {
                // SAFETY: Closing owned read fd once.
                unsafe {
                    let _ = libc::close(self.read_fd);
                }
            }
            self.close_write();
        }
    }

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn eventfd_signal_and_drain_roundtrip() {
        let efd = EventFd::new().unwrap();
        assert!(format!("{efd:?}").contains("EventFd"));

        assert_eq!(efd.drain().unwrap(), 0);

        efd.signal().unwrap();
        efd.signal().unwrap();
        assert_eq!(efd.drain().unwrap(), 2);
        assert_eq!(efd.drain().unwrap(), 0);
    }

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn wait_tcp_accept_or_shutdown_wakes_on_connect_and_signal() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let shutdown = EventFd::new().unwrap();

        // Timeout with no client and no shutdown returns Ok(false).
        assert!(!wait_tcp_accept_or_shutdown(&listener, &shutdown, 10).unwrap());

        // Connecting a client wakes wait_tcp_accept_or_shutdown with Ok(true).
        let _client = std::net::TcpStream::connect(addr).unwrap();
        assert!(wait_tcp_accept_or_shutdown(&listener, &shutdown, 200).unwrap());
        let (_accepted, _) = listener.accept().unwrap();

        // Signaling shutdown wakes wait_tcp_accept_or_shutdown with Ok(false).
        shutdown.signal().unwrap();
        assert!(!wait_tcp_accept_or_shutdown(&listener, &shutdown, 200).unwrap());
    }

    #[test]
    fn read_child_pipes_bounded_captures_stdout_stderr_and_respects_timeout() {
        use std::process::{Command, Stdio};

        #[cfg(windows)]
        let mut cmd = {
            let mut c = Command::new("cmd");
            c.args(["/C", "echo hello_out & echo hello_err 1>&2"]);
            c
        };
        #[cfg(unix)]
        let mut cmd = {
            let mut c = Command::new("sh");
            c.args(["-c", "echo hello_out; echo hello_err >&2"]);
            c
        };

        let mut child = cmd
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (out, err, timed_out) = read_child_pipes_bounded(
            child.stdout.take(),
            child.stderr.take(),
            4096,
            Duration::from_secs(5),
        )
        .unwrap();
        let _ = child.wait();
        assert!(!timed_out);
        assert!(String::from_utf8_lossy(&out).contains("hello_out"));
        assert!(String::from_utf8_lossy(&err).contains("hello_err"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn epoll_reactor_wakes_on_eventfd() {
        let reactor = EpollReactor::new().unwrap();
        let efd = EventFd::new().unwrap();
        assert!(format!("{reactor:?}").contains("EpollReactor"));

        const TOKEN: u64 = 0xDEAD_BEEF;
        reactor
            .add(efd.as_raw_fd(), TOKEN, EpollReactor::READABLE)
            .unwrap();

        let mut events = Vec::new();
        assert_eq!(reactor.wait(&mut events, 0).unwrap(), 0);
        assert!(events.is_empty());

        efd.signal().unwrap();
        let count = reactor.wait(&mut events, 100).unwrap();
        assert_eq!(count, 1);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].token, TOKEN);
        assert_ne!(events[0].events & EpollReactor::READABLE, 0);

        assert_eq!(efd.drain().unwrap(), 1);
        assert_eq!(reactor.wait(&mut events, 0).unwrap(), 0);

        reactor.del(efd.as_raw_fd()).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn poll_two_fds_on_pipes() {
        let mut p1 = PipeGuard::new().unwrap();
        let p2 = PipeGuard::new().unwrap();

        set_nonblocking(p1.read_fd, true).unwrap();
        set_nonblocking(p2.read_fd, true).unwrap();

        assert_eq!(poll_two_fds(None, None, 10).unwrap(), (false, false));
        assert_eq!(
            poll_two_fds(Some(p1.read_fd), Some(p2.read_fd), 5).unwrap(),
            (false, false)
        );

        p1.write_byte(b'A').unwrap();
        assert_eq!(
            poll_two_fds(Some(p1.read_fd), Some(p2.read_fd), 50).unwrap(),
            (true, false)
        );

        p2.write_byte(b'B').unwrap();
        assert_eq!(
            poll_two_fds(Some(p1.read_fd), Some(p2.read_fd), 50).unwrap(),
            (true, true)
        );

        let mut byte = 0u8;
        // SAFETY: `p1.read_fd` has 1 byte ready.
        let n = unsafe { libc::read(p1.read_fd, (&mut byte as *mut u8).cast(), 1) };
        assert_eq!(n, 1);
        assert_eq!(byte, b'A');

        p1.close_write();
        assert_eq!(poll_two_fds(Some(p1.read_fd), None, 50).unwrap(), (true, false));
    }

    #[cfg(windows)]
    #[test]
    fn windows_console_ctrl_handler_marks_event_signaled_and_drains() {
        let efd = EventFd::new().unwrap();
        assert!(!efd.is_signaled());
        let prev = SHUTDOWN_WAKE_HANDLE.swap(efd.raw_handle(), Ordering::AcqRel);
        // SAFETY: `SHUTDOWN_WAKE_HANDLE` holds `efd.raw_handle()` which is live for this test.
        let handled = unsafe { console_ctrl_handler(win32::CTRL_C_EVENT) };
        SHUTDOWN_WAKE_HANDLE.store(prev, Ordering::Release);
        assert_eq!(handled, 1);
        assert!(efd.is_signaled());
        assert_eq!(efd.drain().unwrap(), 1);
        assert!(!efd.is_signaled());
    }
}
