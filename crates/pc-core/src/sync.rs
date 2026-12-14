//! Bare-metal shutdown coordination backed by `AtomicBool` and `pc_metal::epoll_rt::EventFd`.

use std::fmt;
use std::io;
#[cfg(unix)]
#[allow(unused_imports)]
use std::os::unix::io::{AsRawFd as _, RawFd};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use pc_metal::epoll_rt::EventFd;

struct ShutdownInner {
    triggered: AtomicBool,
    event_fd: Option<EventFd>,
}

/// Cloneable shutdown signal integrating an atomic flag with a Linux `eventfd`
/// so epoll loops wake immediately on graceful shutdown or `SIGINT`/`SIGTERM`.
#[derive(Clone)]
pub struct ShutdownSignal {
    inner: Arc<ShutdownInner>,
}

impl fmt::Debug for ShutdownSignal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut s = f.debug_struct("ShutdownSignal");
        s.field("triggered", &self.is_triggered());
        #[cfg(unix)]
        s.field("raw_fd", &self.as_raw_fd());
        #[cfg(not(unix))]
        s.field("has_event", &self.inner.event_fd.is_some());
        s.finish()
    }
}

impl Default for ShutdownSignal {
    fn default() -> Self {
        Self::new_unwrapped()
    }
}

impl ShutdownSignal {
    /// Creates a new `ShutdownSignal` backed by a fresh Linux `eventfd`.
    pub fn new() -> io::Result<Self> {
        let event_fd = EventFd::new()?;
        Ok(Self {
            inner: Arc::new(ShutdownInner {
                triggered: AtomicBool::new(false),
                event_fd: Some(event_fd),
            }),
        })
    }

    /// Creates a new `ShutdownSignal`, falling back to atomic-only signaling if `eventfd` creation fails.
    #[must_use]
    pub fn new_unwrapped() -> Self {
        Self {
            inner: Arc::new(ShutdownInner {
                triggered: AtomicBool::new(false),
                event_fd: EventFd::new().ok(),
            }),
        }
    }

    /// Signals shutdown to all waiters and wakes any `epoll_wait` watching [`Self::as_raw_fd`].
    pub fn trigger(&self) {
        self.inner.triggered.store(true, Ordering::Release);
        if let Some(ref efd) = self.inner.event_fd {
            let _ = efd.signal();
        }
    }

    /// Returns `true` once [`Self::trigger`] has been called.
    #[must_use]
    pub fn is_triggered(&self) -> bool {
        if self.inner.triggered.load(Ordering::Acquire) {
            return true;
        }
        #[cfg(windows)]
        if self.inner.event_fd.as_ref().is_some_and(EventFd::is_signaled) {
            self.inner.triggered.store(true, Ordering::Release);
            return true;
        }
        false
    }

    /// Returns the underlying `eventfd` file descriptor for epoll registration, or `-1` if unavailable.
    #[cfg(unix)]
    #[must_use]
    pub fn as_raw_fd(&self) -> RawFd {
        self.inner
            .event_fd
            .as_ref()
            .map_or(-1, |efd| efd.as_raw_fd())
    }

    /// Returns a reference to the underlying [`EventFd`] if available.
    #[must_use]
    pub fn event_fd(&self) -> Option<&EventFd> {
        self.inner.event_fd.as_ref()
    }

    /// Installs process-wide shutdown signal handlers (`SIGINT`/`SIGTERM` on Unix,
    /// `SetConsoleCtrlHandler` on Windows) that wake this shutdown signal.
    pub fn install_ctrlc_handler(&self) -> io::Result<()> {
        #[cfg(unix)]
        {
            let fd = self.as_raw_fd();
            if fd < 0 {
                return Err(io::Error::other("shutdown eventfd is unavailable"));
            }
            pc_metal::epoll_rt::install_shutdown_signal_handler(fd)
        }
        #[cfg(windows)]
        {
            let Some(efd) = self.event_fd() else {
                return Err(io::Error::other("shutdown event is unavailable"));
            };
            pc_metal::epoll_rt::install_shutdown_signal_handler(efd)
        }
        #[cfg(not(any(unix, windows)))]
        {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "shutdown signal handler requires Unix or Windows",
            ))
        }
    }
}

#[cfg(test)]
#[allow(clippy::panic, clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn shutdown_signal_transitions_cleanly() {
        let sig = ShutdownSignal::new().expect("create shutdown signal");
        let clone = sig.clone();
        assert!(!sig.is_triggered());
        assert!(!clone.is_triggered());
        #[cfg(unix)]
        assert!(sig.as_raw_fd() >= 0);
        #[cfg(windows)]
        assert!(sig.event_fd().is_some());

        sig.trigger();
        assert!(sig.is_triggered());
        assert!(clone.is_triggered());
    }

    #[cfg(windows)]
    #[test]
    fn windows_external_event_signal_trips_is_triggered() {
        let sig = ShutdownSignal::new().expect("create shutdown signal");
        let clone = sig.clone();
        assert!(!sig.is_triggered());
        sig.event_fd().expect("event_fd").signal().expect("signal event");
        assert!(sig.is_triggered());
        assert!(clone.is_triggered());
    }
}
