//! Cross-platform system sleep and display-idle inhibition during active media playback.
//!
//! While playback is in [`PlaybackState::Playing`] or [`PlaybackState::Buffering`], holds an OS
//! power/idle inhibitor behind an RAII [`Drop`] guard and releases it immediately on pause, stop,
//! end, error, close, or drop so locks never leak:
//! - **Linux / Nimbus OS**: `org.freedesktop.login1.Manager.Inhibit("idle:sleep", "Nimbus", "Media playback active", "block")`
//!   over system D-Bus; dropping the returned file descriptor releases the lock immediately.
//! - **Windows**: `SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED)`
//!   held on a dedicated thread so release always restores `ES_CONTINUOUS` on the exact same OS thread.
//! - **macOS**: `IOPMAssertionCreateWithName` (`PreventUserIdleDisplaySleep`), released via
//!   `IOPMAssertionRelease` on drop.

use nimbus_playback::PlaybackState;
use std::future::Future;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// Returns `true` when the system should prevent display idle and sleep.
pub fn should_inhibit(state: PlaybackState) -> bool {
    matches!(state, PlaybackState::Playing | PlaybackState::Buffering)
}

trait InhibitGuard: Send + std::fmt::Debug {}

/// Tracks playback state and holds at most one OS sleep/idle inhibitor guard.
pub struct SleepInhibitor {
    desired: AtomicBool,
    guard: Mutex<Option<Box<dyn InhibitGuard>>>,
    acquire_lock: tokio::sync::Mutex<()>,
}

impl Default for SleepInhibitor {
    fn default() -> Self {
        Self::new()
    }
}

impl SleepInhibitor {
    pub fn new() -> Self {
        Self { desired: AtomicBool::new(false), guard: Mutex::new(None), acquire_lock: tokio::sync::Mutex::new(()) }
    }

    /// Synchronize the OS inhibitor with the latest [`PlaybackState`].
    pub async fn sync(&self, state: PlaybackState) {
        self.sync_with(state, platform::acquire).await;
    }

    async fn sync_with<F, Fut>(&self, state: PlaybackState, acquire: F)
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Option<Box<dyn InhibitGuard>>>,
    {
        if !should_inhibit(state) {
            self.release();
            return;
        }
        self.desired.store(true, Ordering::SeqCst);
        if self.is_active() {
            return;
        }

        let _acq = self.acquire_lock.lock().await;
        if !self.desired.load(Ordering::SeqCst) || self.is_active() {
            return;
        }

        let Some(new_guard) = acquire().await else {
            return;
        };

        let stale = {
            let mut slot = self.guard.lock().unwrap_or_else(|e| e.into_inner());
            if self.desired.load(Ordering::SeqCst) && slot.is_none() {
                *slot = Some(new_guard);
                None
            } else {
                Some(new_guard)
            }
        };
        // Drop outside the mutex if playback was paused/stopped while acquiring.
        drop(stale);
    }

    /// Release any held sleep/idle inhibitor immediately (idempotent).
    pub fn release(&self) {
        self.desired.store(false, Ordering::SeqCst);
        let old = {
            let mut slot = self.guard.lock().unwrap_or_else(|e| e.into_inner());
            slot.take()
        };
        drop(old);
    }

    /// Whether an OS inhibitor guard is currently held.
    pub fn is_active(&self) -> bool {
        self.guard.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }
}

impl Drop for SleepInhibitor {
    fn drop(&mut self) {
        self.release();
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::InhibitGuard;
    use std::time::Duration;

    const INHIBIT_TIMEOUT: Duration = Duration::from_secs(3);

    #[derive(Debug)]
    struct LinuxGuard {
        _fd: zbus::zvariant::OwnedFd,
    }

    impl InhibitGuard for LinuxGuard {}

    pub(super) async fn acquire() -> Option<Box<dyn InhibitGuard>> {
        let call = async {
            let conn = zbus::Connection::system().await?;
            let reply = conn
                .call_method(
                    Some("org.freedesktop.login1"),
                    "/org/freedesktop/login1",
                    Some("org.freedesktop.login1.Manager"),
                    "Inhibit",
                    &("idle:sleep", "Nimbus", "Media playback active", "block"),
                )
                .await?;
            let fd: zbus::zvariant::OwnedFd = reply.body().deserialize()?;
            Ok::<_, zbus::Error>(fd)
        };

        match tokio::time::timeout(INHIBIT_TIMEOUT, call).await {
            Ok(Ok(fd)) => {
                tracing::debug!("acquired systemd-logind idle:sleep inhibitor");
                Some(Box::new(LinuxGuard { _fd: fd }))
            }
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "failed to acquire systemd-logind idle:sleep inhibitor");
                None
            }
            Err(_) => {
                tracing::warn!("timed out acquiring systemd-logind idle:sleep inhibitor");
                None
            }
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::InhibitGuard;
    use std::sync::mpsc;
    use std::thread::JoinHandle;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetThreadExecutionState(es_flags: u32) -> u32;
    }

    const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
    const ES_DISPLAY_REQUIRED: u32 = 0x0000_0002;
    const ES_CONTINUOUS: u32 = 0x8000_0000;

    /// Holds a dedicated thread for `SetThreadExecutionState` because execution state is per-thread
    /// on Windows and Tokio async tasks migrate between worker threads.
    #[derive(Debug)]
    struct WindowsGuard {
        release_tx: Option<mpsc::SyncSender<()>>,
        thread: Option<JoinHandle<()>>,
    }

    impl Drop for WindowsGuard {
        fn drop(&mut self) {
            drop(self.release_tx.take());
            if let Some(handle) = self.thread.take() {
                let _ = handle.join();
            }
        }
    }

    impl InhibitGuard for WindowsGuard {}

    pub(super) async fn acquire() -> Option<Box<dyn InhibitGuard>> {
        let (release_tx, release_rx) = mpsc::sync_channel::<()>(0);
        let (ready_tx, ready_rx) = mpsc::sync_channel::<bool>(1);

        let thread = match std::thread::Builder::new().name("sleep-inhibitor".into()).spawn(move || {
            // SAFETY: Plain Win32 call with valid `EXECUTION_STATE` bitmask flags.
            let prev = unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED) };
            if prev == 0 {
                tracing::warn!("SetThreadExecutionState failed to acquire sleep/display inhibitor");
                let _ = ready_tx.send(false);
                return;
            }
            let _ = ready_tx.send(true);
            let _ = release_rx.recv();
            // SAFETY: Restores the same OS thread's execution state to normal before thread exit.
            let cleared = unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
            if cleared == 0 {
                tracing::warn!("SetThreadExecutionState failed to release sleep/display inhibitor");
            }
        }) {
            Ok(handle) => handle,
            Err(e) => {
                tracing::warn!(error = %e, "failed to spawn Windows sleep inhibitor thread");
                return None;
            }
        };

        if ready_rx.recv().unwrap_or(false) {
            tracing::debug!("acquired Windows SetThreadExecutionState sleep/display inhibitor");
            Some(Box::new(WindowsGuard { release_tx: Some(release_tx), thread: Some(thread) }))
        } else {
            let _ = thread.join();
            None
        }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::InhibitGuard;
    use std::ffi::{c_char, c_void};

    type CFAllocatorRef = *const c_void;
    type CFStringRef = *const c_void;
    type IOPMAssertionID = u32;
    type IOPMAssertionLevel = u32;
    type IOReturn = i32;

    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    const K_IOPM_ASSERTION_LEVEL_ON: IOPMAssertionLevel = 255;
    const K_IO_RETURN_SUCCESS: IOReturn = 0;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringCreateWithCString(alloc: CFAllocatorRef, c_str: *const c_char, encoding: u32) -> CFStringRef;
        fn CFRelease(cf: *const c_void);
    }

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPMAssertionCreateWithName(
            assertion_type: CFStringRef,
            assertion_level: IOPMAssertionLevel,
            assertion_name: CFStringRef,
            assertion_id: *mut IOPMAssertionID,
        ) -> IOReturn;
        fn IOPMAssertionRelease(assertion_id: IOPMAssertionID) -> IOReturn;
    }

    #[derive(Debug)]
    struct MacOsGuard {
        id: IOPMAssertionID,
    }

    impl Drop for MacOsGuard {
        fn drop(&mut self) {
            // SAFETY: `self.id` was created by `IOPMAssertionCreateWithName` and is released once on drop.
            let rc = unsafe { IOPMAssertionRelease(self.id) };
            if rc != K_IO_RETURN_SUCCESS {
                tracing::warn!(rc, "IOPMAssertionRelease failed");
            }
        }
    }

    impl InhibitGuard for MacOsGuard {}

    pub(super) async fn acquire() -> Option<Box<dyn InhibitGuard>> {
        // SAFETY: Valid NUL-terminated UTF-8 strings; both CFStrings are unconditionally released below.
        unsafe {
            let assertion_type =
                CFStringCreateWithCString(std::ptr::null(), c"PreventUserIdleDisplaySleep".as_ptr(), K_CF_STRING_ENCODING_UTF8);
            let assertion_name =
                CFStringCreateWithCString(std::ptr::null(), c"Nimbus Media playback active".as_ptr(), K_CF_STRING_ENCODING_UTF8);
            if assertion_type.is_null() || assertion_name.is_null() {
                if !assertion_type.is_null() {
                    CFRelease(assertion_type);
                }
                if !assertion_name.is_null() {
                    CFRelease(assertion_name);
                }
                tracing::warn!("CFStringCreateWithCString failed for macOS sleep inhibitor");
                return None;
            }
            let mut id: IOPMAssertionID = 0;
            let rc = IOPMAssertionCreateWithName(assertion_type, K_IOPM_ASSERTION_LEVEL_ON, assertion_name, &mut id);
            CFRelease(assertion_type);
            CFRelease(assertion_name);
            if rc != K_IO_RETURN_SUCCESS {
                tracing::warn!(rc, "IOPMAssertionCreateWithName failed");
                return None;
            }
            tracing::debug!(id, "acquired macOS IOKit display/idle sleep assertion");
            Some(Box::new(MacOsGuard { id }))
        }
    }
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
mod platform {
    use super::InhibitGuard;

    pub(super) async fn acquire() -> Option<Box<dyn InhibitGuard>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    #[derive(Debug)]
    struct MockGuard {
        active: Arc<AtomicUsize>,
    }

    impl Drop for MockGuard {
        fn drop(&mut self) {
            self.active.fetch_sub(1, Ordering::SeqCst);
        }
    }

    impl InhibitGuard for MockGuard {}

    #[test]
    fn should_inhibit_matches_only_playing_and_buffering() {
        assert!(should_inhibit(PlaybackState::Playing));
        assert!(should_inhibit(PlaybackState::Buffering));
        assert!(!should_inhibit(PlaybackState::Idle));
        assert!(!should_inhibit(PlaybackState::Resolving));
        assert!(!should_inhibit(PlaybackState::Ready));
        assert!(!should_inhibit(PlaybackState::Paused));
        assert!(!should_inhibit(PlaybackState::Ended));
        assert!(!should_inhibit(PlaybackState::Failed));
    }

    #[tokio::test]
    async fn transitions_acquire_idempotently_and_release_on_pause_error_or_drop() {
        let active = Arc::new(AtomicUsize::new(0));
        let acquisitions = Arc::new(AtomicUsize::new(0));
        let make_acquire = || {
            let active = active.clone();
            let acquisitions = acquisitions.clone();
            move || async move {
                acquisitions.fetch_add(1, Ordering::SeqCst);
                active.fetch_add(1, Ordering::SeqCst);
                Some(Box::new(MockGuard { active }) as Box<dyn InhibitGuard>)
            }
        };

        let inh = SleepInhibitor::new();
        inh.sync_with(PlaybackState::Buffering, make_acquire()).await;
        assert!(inh.is_active());
        assert_eq!(active.load(Ordering::SeqCst), 1);
        assert_eq!(acquisitions.load(Ordering::SeqCst), 1);

        // Transitioning Buffering -> Playing must reuse the held guard without double-acquiring.
        inh.sync_with(PlaybackState::Playing, make_acquire()).await;
        assert!(inh.is_active());
        assert_eq!(active.load(Ordering::SeqCst), 1);
        assert_eq!(acquisitions.load(Ordering::SeqCst), 1);

        // Pausing immediately releases.
        inh.sync_with(PlaybackState::Paused, make_acquire()).await;
        assert!(!inh.is_active());
        assert_eq!(active.load(Ordering::SeqCst), 0);

        // Resuming acquires again; Failed releases immediately.
        inh.sync_with(PlaybackState::Playing, make_acquire()).await;
        assert_eq!(active.load(Ordering::SeqCst), 1);
        assert_eq!(acquisitions.load(Ordering::SeqCst), 2);
        inh.sync_with(PlaybackState::Failed, make_acquire()).await;
        assert_eq!(active.load(Ordering::SeqCst), 0);

        // Dropping while active always releases the guard.
        inh.sync_with(PlaybackState::Playing, make_acquire()).await;
        assert_eq!(active.load(Ordering::SeqCst), 1);
        drop(inh);
        assert_eq!(active.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn release_during_in_flight_acquire_never_leaks() {
        let active = Arc::new(AtomicUsize::new(0));
        let inh = Arc::new(SleepInhibitor::new());
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (proceed_tx, proceed_rx) = tokio::sync::oneshot::channel();

        let inh_bg = inh.clone();
        let active_bg = active.clone();
        let task = tokio::spawn(async move {
            inh_bg
                .sync_with(PlaybackState::Playing, || async move {
                    let _ = started_tx.send(());
                    let _ = proceed_rx.await;
                    active_bg.fetch_add(1, Ordering::SeqCst);
                    Some(Box::new(MockGuard { active: active_bg }) as Box<dyn InhibitGuard>)
                })
                .await;
        });

        started_rx.await.unwrap();
        inh.release();
        let _ = proceed_tx.send(());
        task.await.unwrap();

        assert!(!inh.is_active());
        assert_eq!(active.load(Ordering::SeqCst), 0, "stale guard must be dropped immediately");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn windows_native_inhibitor_acquires_and_releases_cleanly() {
        let inh = SleepInhibitor::new();
        inh.sync(PlaybackState::Playing).await;
        assert!(inh.is_active());
        inh.sync(PlaybackState::Paused).await;
        assert!(!inh.is_active());
    }
}
