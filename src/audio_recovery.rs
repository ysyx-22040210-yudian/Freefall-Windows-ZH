//! Bounded exponential backoff, callback stall detection, error classification,
//! and blocking stream supervision for resilient cross-platform audio recovery.
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
    mpsc::{self, RecvTimeoutError},
};
use std::time::{Duration, Instant};

/// Bounded exponential backoff settings for automatic audio stream recovery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackoffPolicy {
    /// Delay before the first reconnect attempt.
    pub initial_delay: Duration,
    /// Upper bound on backoff delay between reconnect attempts.
    pub max_delay: Duration,
    /// Maximum number of consecutive reconnect attempts before giving up.
    pub max_retries: usize,
    /// Minimum duration of healthy streaming before consecutive retry state resets.
    pub stable_reset: Duration,
}

#[allow(dead_code)]
impl BackoffPolicy {
    /// Policy for WebRTC session audio streams (`freefall-rtc`):
    /// ~4.7 s total across 6 attempts (`100, 200, 400, 800, 1600, 1600` ms) so
    /// PipeWire/PulseAudio restarts and USB/Bluetooth hot-plugs recover while
    /// silence frames keep the RTP session alive.
    pub const RTC: Self = Self {
        initial_delay: Duration::from_millis(100),
        max_delay: Duration::from_millis(1_600),
        max_retries: 6,
        stable_reset: Duration::from_secs(5),
    };

    /// Policy for always-listening wake-word microphone streams:
    /// ~22.2 s total across 9 attempts (`200, 400, 800, 1600, 3200, 4000×4` ms)
    /// to ride out dock replugs, Bluetooth profile transitions, and audio server restarts.
    pub const WAKE: Self = Self {
        initial_delay: Duration::from_millis(200),
        max_delay: Duration::from_secs(4),
        max_retries: 9,
        stable_reset: Duration::from_secs(5),
    };
}

/// Decision returned by [`RetryState::on_failure`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetryDecision {
    /// Tear down the broken stream, wait `delay`, and attempt reconnection.
    Retry {
        attempt: usize,
        max_retries: usize,
        delay: Duration,
    },
    /// All bounded retries have been exhausted; surface a terminal error.
    Exhausted { attempts: usize },
}

/// Tracks consecutive failure counts, exponential backoff delays, and healthy-stream
/// stability resets so flapping devices exhaust retries while long-lived streams
/// recover quickly on later hot-plug events.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct RetryState {
    policy: BackoffPolicy,
    attempts: usize,
    current_delay: Duration,
    connected_since: Option<Instant>,
    had_activity: bool,
    allow_idle_stability: bool,
}

#[allow(dead_code)]
impl RetryState {
    pub fn new(policy: BackoffPolicy) -> Self {
        Self {
            policy,
            attempts: 0,
            current_delay: policy.initial_delay,
            connected_since: None,
            had_activity: false,
            allow_idle_stability: false,
        }
    }

    /// Allow an idle stream (such as a suspended PulseAudio/PipeWire monitor) to
    /// count as stable once it stays open past `policy.stable_reset` without exiting.
    pub fn with_idle_stability(mut self, allow: bool) -> Self {
        self.allow_idle_stability = allow;
        self
    }

    pub fn policy(&self) -> BackoffPolicy {
        self.policy
    }

    pub fn attempts(&self) -> usize {
        self.attempts
    }

    pub fn mark_connected(&mut self, now: Instant) {
        self.connected_since = Some(now);
        self.had_activity = false;
    }

    pub fn mark_activity(&mut self, now: Instant) {
        self.had_activity = true;
        if self.is_stable_at(now) {
            self.reset_backoff();
        }
    }

    fn is_stable_at(&self, now: Instant) -> bool {
        let active_ok = self.had_activity || self.allow_idle_stability;
        active_ok
            && self.connected_since.is_some_and(|since| {
                now.saturating_duration_since(since) >= self.policy.stable_reset
            })
    }

    fn reset_backoff(&mut self) {
        self.attempts = 0;
        self.current_delay = self.policy.initial_delay;
    }

    pub fn on_failure(&mut self, now: Instant) -> RetryDecision {
        if self.is_stable_at(now) {
            self.reset_backoff();
        }
        self.connected_since = None;
        self.had_activity = false;

        if self.attempts >= self.policy.max_retries {
            return RetryDecision::Exhausted {
                attempts: self.attempts,
            };
        }

        let delay = self.current_delay;
        self.attempts += 1;
        self.current_delay = self
            .current_delay
            .saturating_mul(2)
            .min(self.policy.max_delay);
        RetryDecision::Retry {
            attempt: self.attempts,
            max_retries: self.policy.max_retries,
            delay,
        }
    }
}

/// Detects silent stream hangs where the audio backend stops invoking callbacks
/// (for example during Bluetooth profile switches or hung USB endpoints) without
/// mistaking quiet/muted audio for a stall.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct ActivityWatchdog {
    timeout: Duration,
    last_activity: Instant,
}

#[allow(dead_code)]
impl ActivityWatchdog {
    /// Default callback inactivity threshold before assuming a WASAPI stream has stalled.
    pub const DEFAULT_STALL_TIMEOUT: Duration = Duration::from_secs(3);

    pub fn new(timeout: Duration, now: Instant) -> Self {
        Self {
            timeout,
            last_activity: now,
        }
    }

    pub fn record_activity(&mut self, now: Instant) {
        if now > self.last_activity {
            self.last_activity = now;
        }
    }

    pub fn is_stalled(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.last_activity) >= self.timeout
    }

    pub fn remaining(&self, now: Instant) -> Duration {
        self.timeout
            .saturating_sub(now.saturating_duration_since(self.last_activity))
    }
}

/// Lock-free monotonic millisecond heartbeat shared between an audio callback and
/// its supervisor thread. Zero indicates no callback has fired yet for this stream;
/// non-zero stores `elapsed_ms + 1`.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct ActivityHeartbeat {
    epoch: Instant,
    stamp: Arc<AtomicU64>,
}

#[allow(dead_code)]
impl ActivityHeartbeat {
    pub fn new(epoch: Instant) -> Self {
        Self {
            epoch,
            stamp: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn mark(&self) {
        let ms = self
            .epoch
            .elapsed()
            .as_millis()
            .min(u128::from(u64::MAX - 1)) as u64;
        self.stamp.store(ms + 1, Ordering::Relaxed);
    }

    pub fn last_instant(&self) -> Option<Instant> {
        let raw = self.stamp.load(Ordering::Relaxed);
        (raw > 0).then(|| self.epoch + Duration::from_millis(raw - 1))
    }
}

/// Action to take in response to a backend audio stream error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum RecoveryAction {
    /// Non-fatal glitch or informational notice; keep the active stream running.
    Ignore,
    /// Stream or device invalidated; tear down and reopen on the current default device.
    Reconnect,
    /// Permanent unavailability (e.g., OS permission denied); fail immediately.
    Fatal,
}

/// Platform-independent classification of audio backend error categories (mirroring
/// `cpal::ErrorKind` so the decision table is verified on every OS).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum AudioErrorKind {
    DeviceBusy,
    DeviceChanged,
    DeviceNotAvailable,
    HostUnavailable,
    InvalidInput,
    PermissionDenied,
    RealtimeDenied,
    ResourceExhausted,
    StreamInvalidated,
    UnsupportedConfig,
    UnsupportedOperation,
    Xrun,
    BackendError,
    Other,
}

#[allow(dead_code)]
pub fn classify_error_kind(kind: AudioErrorKind) -> RecoveryAction {
    match kind {
        AudioErrorKind::Xrun | AudioErrorKind::RealtimeDenied | AudioErrorKind::DeviceChanged => {
            RecoveryAction::Ignore
        }
        AudioErrorKind::PermissionDenied => RecoveryAction::Fatal,
        AudioErrorKind::DeviceNotAvailable
        | AudioErrorKind::StreamInvalidated
        | AudioErrorKind::DeviceBusy
        | AudioErrorKind::HostUnavailable
        | AudioErrorKind::ResourceExhausted
        | AudioErrorKind::UnsupportedConfig
        | AudioErrorKind::UnsupportedOperation
        | AudioErrorKind::InvalidInput
        | AudioErrorKind::BackendError
        | AudioErrorKind::Other => RecoveryAction::Reconnect,
    }
}

#[cfg(windows)]
#[allow(dead_code)]
pub fn classify_cpal_error(err: &cpal::Error) -> RecoveryAction {
    use cpal::ErrorKind;
    let mapped = match err.kind() {
        ErrorKind::DeviceBusy => AudioErrorKind::DeviceBusy,
        ErrorKind::DeviceChanged => AudioErrorKind::DeviceChanged,
        ErrorKind::DeviceNotAvailable => AudioErrorKind::DeviceNotAvailable,
        ErrorKind::HostUnavailable => AudioErrorKind::HostUnavailable,
        ErrorKind::InvalidInput => AudioErrorKind::InvalidInput,
        ErrorKind::PermissionDenied => AudioErrorKind::PermissionDenied,
        ErrorKind::RealtimeDenied => AudioErrorKind::RealtimeDenied,
        ErrorKind::ResourceExhausted => AudioErrorKind::ResourceExhausted,
        ErrorKind::StreamInvalidated => AudioErrorKind::StreamInvalidated,
        ErrorKind::UnsupportedConfig => AudioErrorKind::UnsupportedConfig,
        ErrorKind::UnsupportedOperation => AudioErrorKind::UnsupportedOperation,
        ErrorKind::Xrun => AudioErrorKind::Xrun,
        ErrorKind::BackendError => AudioErrorKind::BackendError,
        _ => AudioErrorKind::Other,
    };
    classify_error_kind(mapped)
}

/// Control messages delivered to [`run_blocking_supervisor`].
#[derive(Debug)]
#[allow(dead_code)]
pub enum SupervisorEvent {
    Stop,
    Active {
        generation: u64,
    },
    StreamError {
        generation: u64,
        action: RecoveryAction,
        detail: String,
    },
}

/// Error returned by the stream opener callback in [`run_blocking_supervisor`].
#[derive(Debug)]
#[allow(dead_code)]
pub struct OpenFailure {
    pub action: RecoveryAction,
    pub detail: String,
}

/// Active stream handle monitored by [`run_blocking_supervisor`].
#[allow(dead_code)]
pub struct ActiveStream<S> {
    pub stream: S,
    pub label: String,
    pub heartbeat: ActivityHeartbeat,
}

/// Lifecycle notices emitted by [`run_blocking_supervisor`] for logging and UI status.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum SupervisorNotice {
    Opened {
        label: String,
        recovered: bool,
    },
    Active {
        label: String,
        recovered: bool,
    },
    Reconnecting {
        reason: String,
        attempt: usize,
        max_retries: usize,
        delay: Duration,
    },
    Failed(String),
}

#[allow(dead_code)]
fn wait_backoff(delay: Duration, ctrl_rx: &mpsc::Receiver<SupervisorEvent>) -> bool {
    let deadline = Instant::now() + delay;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return true;
        }
        match ctrl_rx.recv_timeout(remaining) {
            Ok(SupervisorEvent::Stop) | Err(RecvTimeoutError::Disconnected) => return false,
            Ok(_) => {} // Ignore stale events from a previously dropped stream.
            Err(RecvTimeoutError::Timeout) => return true,
        }
    }
}

#[allow(dead_code)]
fn stop_requested(ctrl_rx: &mpsc::Receiver<SupervisorEvent>) -> bool {
    loop {
        match ctrl_rx.try_recv() {
            Ok(SupervisorEvent::Stop) | Err(mpsc::TryRecvError::Disconnected) => return true,
            Ok(_) => {}
            Err(mpsc::TryRecvError::Empty) => return false,
        }
    }
}

/// Supervises a blocking/callback-driven audio stream (such as WASAPI via `cpal`)
/// with generation-tagged error handling, callback stall detection, bounded
/// exponential backoff, and immediate cancellation on `SupervisorEvent::Stop`.
///
/// Returns `None` on clean stop, or `Some(reason)` when recovery exhausts retries
/// or hits a permanent error.
#[allow(dead_code)]
pub fn run_blocking_supervisor<S, FOpen, FNotice>(
    policy: BackoffPolicy,
    stall_timeout: Duration,
    ctrl_rx: &mpsc::Receiver<SupervisorEvent>,
    mut open_stream: FOpen,
    mut on_notice: FNotice,
) -> Option<String>
where
    FOpen: FnMut(u64) -> Result<ActiveStream<S>, OpenFailure>,
    FNotice: FnMut(SupervisorNotice),
{
    let mut retry = RetryState::new(policy);
    let mut generation = 0u64;
    let mut recovering = false;

    loop {
        if stop_requested(ctrl_rx) {
            return None;
        }

        generation += 1;
        let (action, reason) = match open_stream(generation) {
            Ok(active) => {
                let opened_at = Instant::now();
                retry.mark_connected(opened_at);
                let mut watchdog = ActivityWatchdog::new(stall_timeout, opened_at);
                let mut announced_active = false;
                on_notice(SupervisorNotice::Opened {
                    label: active.label.clone(),
                    recovered: recovering,
                });

                let failure = loop {
                    let now = Instant::now();
                    if let Some(last) = active.heartbeat.last_instant() {
                        watchdog.record_activity(last);
                        retry.mark_activity(now);
                        if !announced_active {
                            announced_active = true;
                            let was_recovering = recovering;
                            recovering = false;
                            on_notice(SupervisorNotice::Active {
                                label: active.label.clone(),
                                recovered: was_recovering,
                            });
                        }
                    }

                    if watchdog.is_stalled(now) {
                        break Some((
                            RecoveryAction::Reconnect,
                            format!(
                                "audio stream stalled (no callbacks for {:.1}s)",
                                stall_timeout.as_secs_f64()
                            ),
                        ));
                    }

                    match ctrl_rx.recv_timeout(watchdog.remaining(now)) {
                        Ok(SupervisorEvent::Stop) | Err(RecvTimeoutError::Disconnected) => {
                            break None;
                        }
                        Ok(SupervisorEvent::Active { generation: g }) if g == generation => {
                            let now = Instant::now();
                            watchdog.record_activity(now);
                            retry.mark_activity(now);
                            if !announced_active {
                                announced_active = true;
                                let was_recovering = recovering;
                                recovering = false;
                                on_notice(SupervisorNotice::Active {
                                    label: active.label.clone(),
                                    recovered: was_recovering,
                                });
                            }
                        }
                        Ok(SupervisorEvent::StreamError {
                            generation: g,
                            action,
                            detail,
                        }) if g == generation => {
                            if action == RecoveryAction::Ignore {
                                continue;
                            }
                            break Some((action, detail));
                        }
                        Ok(_) => continue, // Ignore stale event from older generation.
                        Err(RecvTimeoutError::Timeout) => continue,
                    }
                };

                // Drop the old stream before waiting or reopening so cpal joins its
                // audio thread cleanly and no callbacks from the old device linger.
                drop(active);

                failure?
            }
            Err(OpenFailure { action, detail }) => (action, detail),
        };

        if action == RecoveryAction::Fatal {
            on_notice(SupervisorNotice::Failed(reason.clone()));
            return Some(reason);
        }

        match retry.on_failure(Instant::now()) {
            RetryDecision::Retry {
                attempt,
                max_retries,
                delay,
            } => {
                recovering = true;
                on_notice(SupervisorNotice::Reconnecting {
                    reason,
                    attempt,
                    max_retries,
                    delay,
                });
                if !wait_backoff(delay, ctrl_rx) {
                    return None;
                }
            }
            RetryDecision::Exhausted { attempts } => {
                let msg = format!("recovery exhausted after {attempts} attempts: {reason}");
                on_notice(SupervisorNotice::Failed(msg.clone()));
                return Some(msg);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn exponential_backoff_is_bounded_and_exhausts_cleanly() {
        let policy = BackoffPolicy {
            initial_delay: Duration::from_millis(100),
            max_delay: Duration::from_millis(350),
            max_retries: 4,
            stable_reset: Duration::from_secs(5),
        };
        let mut retry = RetryState::new(policy);
        let t0 = Instant::now();

        assert_eq!(
            retry.on_failure(t0),
            RetryDecision::Retry {
                attempt: 1,
                max_retries: 4,
                delay: Duration::from_millis(100),
            }
        );
        assert_eq!(
            retry.on_failure(t0 + Duration::from_millis(100)),
            RetryDecision::Retry {
                attempt: 2,
                max_retries: 4,
                delay: Duration::from_millis(200),
            }
        );
        assert_eq!(
            retry.on_failure(t0 + Duration::from_millis(300)),
            RetryDecision::Retry {
                attempt: 3,
                max_retries: 4,
                delay: Duration::from_millis(350),
            }
        );
        assert_eq!(
            retry.on_failure(t0 + Duration::from_millis(650)),
            RetryDecision::Retry {
                attempt: 4,
                max_retries: 4,
                delay: Duration::from_millis(350),
            }
        );
        assert_eq!(
            retry.on_failure(t0 + Duration::from_secs(1)),
            RetryDecision::Exhausted { attempts: 4 }
        );
    }

    #[test]
    fn flapping_stream_does_not_reset_retries_but_stable_active_stream_does() {
        let policy = BackoffPolicy {
            initial_delay: Duration::from_millis(50),
            max_delay: Duration::from_millis(400),
            max_retries: 3,
            stable_reset: Duration::from_secs(5),
        };
        let mut retry = RetryState::new(policy);
        let t0 = Instant::now();

        // Stream opens and immediately fails after 10 ms -> does NOT reset retries.
        retry.mark_connected(t0);
        retry.mark_activity(t0 + Duration::from_millis(5));
        assert_eq!(
            retry.on_failure(t0 + Duration::from_millis(10)),
            RetryDecision::Retry {
                attempt: 1,
                max_retries: 3,
                delay: Duration::from_millis(50),
            }
        );

        // Stream opens, stays open 10 s WITHOUT any activity -> still does NOT reset
        // (guards against stalled WASAPI streams resetting the retry budget).
        retry.mark_connected(t0 + Duration::from_millis(60));
        assert_eq!(
            retry.on_failure(t0 + Duration::from_secs(10)),
            RetryDecision::Retry {
                attempt: 2,
                max_retries: 3,
                delay: Duration::from_millis(100),
            }
        );

        // Stream opens, produces activity, and stays healthy past stable_reset -> resets!
        let t_ok = t0 + Duration::from_secs(11);
        retry.mark_connected(t_ok);
        retry.mark_activity(t_ok + Duration::from_millis(20));
        retry.mark_activity(t_ok + Duration::from_secs(6));
        assert_eq!(retry.attempts(), 0);
        assert_eq!(
            retry.on_failure(t_ok + Duration::from_secs(7)),
            RetryDecision::Retry {
                attempt: 1,
                max_retries: 3,
                delay: Duration::from_millis(50),
            }
        );
    }

    #[test]
    fn idle_stability_allows_suspended_monitor_to_reset_after_stable_uptime() {
        let policy = BackoffPolicy {
            initial_delay: Duration::from_millis(50),
            max_delay: Duration::from_millis(200),
            max_retries: 2,
            stable_reset: Duration::from_secs(5),
        };
        let mut retry = RetryState::new(policy).with_idle_stability(true);
        let t0 = Instant::now();
        assert_eq!(
            retry.on_failure(t0),
            RetryDecision::Retry {
                attempt: 1,
                max_retries: 2,
                delay: Duration::from_millis(50),
            }
        );
        retry.mark_connected(t0 + Duration::from_millis(50));
        assert_eq!(
            retry.on_failure(t0 + Duration::from_secs(6)),
            RetryDecision::Retry {
                attempt: 1,
                max_retries: 2,
                delay: Duration::from_millis(50),
            }
        );
    }

    #[test]
    fn activity_watchdog_tracks_liveness_and_detects_stalls() {
        let t0 = Instant::now();
        let mut watchdog = ActivityWatchdog::new(Duration::from_secs(3), t0);
        assert!(!watchdog.is_stalled(t0 + Duration::from_secs(2)));
        assert_eq!(
            watchdog.remaining(t0 + Duration::from_secs(2)),
            Duration::from_secs(1)
        );

        watchdog.record_activity(t0 + Duration::from_secs(2));
        assert!(!watchdog.is_stalled(t0 + Duration::from_secs(4)));
        assert_eq!(
            watchdog.remaining(t0 + Duration::from_secs(4)),
            Duration::from_secs(1)
        );
        assert!(watchdog.is_stalled(t0 + Duration::from_secs(5)));
        assert_eq!(
            watchdog.remaining(t0 + Duration::from_secs(6)),
            Duration::ZERO
        );
    }

    #[test]
    fn cpal_error_classification_separates_ignore_reconnect_and_fatal() {
        for ignored in [
            AudioErrorKind::Xrun,
            AudioErrorKind::RealtimeDenied,
            AudioErrorKind::DeviceChanged,
        ] {
            assert_eq!(classify_error_kind(ignored), RecoveryAction::Ignore);
        }

        assert_eq!(
            classify_error_kind(AudioErrorKind::PermissionDenied),
            RecoveryAction::Fatal
        );

        for recoverable in [
            AudioErrorKind::DeviceNotAvailable,
            AudioErrorKind::StreamInvalidated,
            AudioErrorKind::DeviceBusy,
            AudioErrorKind::HostUnavailable,
            AudioErrorKind::ResourceExhausted,
            AudioErrorKind::UnsupportedConfig,
            AudioErrorKind::BackendError,
            AudioErrorKind::Other,
        ] {
            assert_eq!(classify_error_kind(recoverable), RecoveryAction::Reconnect);
        }
    }

    #[test]
    fn supervisor_recovers_from_device_invalidation_and_ignores_xruns() {
        let (tx, rx) = mpsc::channel();
        let policy = BackoffPolicy {
            initial_delay: Duration::from_millis(10),
            max_delay: Duration::from_millis(40),
            max_retries: 4,
            stable_reset: Duration::from_secs(5),
        };
        let drops = Arc::new(AtomicUsize::new(0));
        struct DropGuard(Arc<AtomicUsize>);
        impl Drop for DropGuard {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }

        let tx_open = tx.clone();
        let drops_open = drops.clone();
        let mut opens = 0usize;
        let mut notices = Vec::new();
        let epoch = Instant::now();

        let err = run_blocking_supervisor(
            policy,
            Duration::from_secs(2),
            &rx,
            |generation| {
                opens += 1;
                match opens {
                    1 => {
                        let hb = ActivityHeartbeat::new(epoch);
                        hb.mark();
                        // Non-fatal xrun should NOT tear down stream #1.
                        let _ = tx_open.send(SupervisorEvent::StreamError {
                            generation,
                            action: RecoveryAction::Ignore,
                            detail: "xrun".into(),
                        });
                        // Device invalidation MUST tear down stream #1 and trigger reopen.
                        let _ = tx_open.send(SupervisorEvent::StreamError {
                            generation,
                            action: RecoveryAction::Reconnect,
                            detail: "AUDCLNT_E_DEVICE_INVALIDATED".into(),
                        });
                        Ok(ActiveStream {
                            stream: DropGuard(drops_open.clone()),
                            label: "USB Mic".into(),
                            heartbeat: hb,
                        })
                    }
                    2 => Err(OpenFailure {
                        action: RecoveryAction::Reconnect,
                        detail: "No default device during hot-plug".into(),
                    }),
                    3 => {
                        // Old stream #1 must already be dropped before stream #3 opens.
                        assert_eq!(drops_open.load(Ordering::SeqCst), 1);
                        let hb = ActivityHeartbeat::new(epoch);
                        hb.mark();
                        let _ = tx_open.send(SupervisorEvent::Active { generation });
                        // Stale error from generation 1 must be ignored.
                        let _ = tx_open.send(SupervisorEvent::StreamError {
                            generation: 1,
                            action: RecoveryAction::Fatal,
                            detail: "stale".into(),
                        });
                        let _ = tx_open.send(SupervisorEvent::Stop);
                        Ok(ActiveStream {
                            stream: DropGuard(drops_open.clone()),
                            label: "Bluetooth Headset".into(),
                            heartbeat: hb,
                        })
                    }
                    _ => unreachable!(),
                }
            },
            |notice| notices.push(notice),
        );

        assert!(err.is_none(), "expected clean stop, got {err:?}");
        assert_eq!(opens, 3);
        assert_eq!(drops.load(Ordering::SeqCst), 2);
        assert!(matches!(
            notices.as_slice(),
            [
                SupervisorNotice::Opened { label: l1, recovered: false },
                SupervisorNotice::Active { label: l1a, recovered: false },
                SupervisorNotice::Reconnecting { attempt: 1, .. },
                SupervisorNotice::Reconnecting { attempt: 2, .. },
                SupervisorNotice::Opened { label: l3, recovered: true },
                SupervisorNotice::Active { label: l3a, recovered: true },
            ] if l1 == "USB Mic" && l1a == "USB Mic" && l3 == "Bluetooth Headset" && l3a == "Bluetooth Headset"
        ));
    }

    #[test]
    fn supervisor_detects_silent_stall_and_reopens() {
        let (tx, rx) = mpsc::channel();
        let policy = BackoffPolicy {
            initial_delay: Duration::from_millis(5),
            max_delay: Duration::from_millis(20),
            max_retries: 3,
            stable_reset: Duration::from_secs(5),
        };
        let tx_open = tx.clone();
        let epoch = Instant::now();
        let mut opens = 0usize;
        let mut notices = Vec::new();

        let err = run_blocking_supervisor(
            policy,
            Duration::from_millis(30),
            &rx,
            |generation| {
                opens += 1;
                let hb = ActivityHeartbeat::new(epoch);
                if opens == 2 {
                    hb.mark();
                    let _ = tx_open.send(SupervisorEvent::Active { generation });
                    let _ = tx_open.send(SupervisorEvent::Stop);
                }
                Ok(ActiveStream {
                    stream: (),
                    label: format!("dev-{opens}"),
                    heartbeat: hb,
                })
            },
            |n| notices.push(n),
        );

        assert!(err.is_none());
        assert_eq!(opens, 2);
        assert!(notices.iter().any(|n| matches!(
            n,
            SupervisorNotice::Reconnecting { reason, .. } if reason.contains("stalled")
        )));
        assert!(notices.iter().any(|n| matches!(
            n,
            SupervisorNotice::Active { label, recovered: true } if label == "dev-2"
        )));
    }

    #[test]
    fn supervisor_stops_immediately_during_long_backoff() {
        let (tx, rx) = mpsc::channel();
        let policy = BackoffPolicy {
            initial_delay: Duration::from_secs(30),
            max_delay: Duration::from_secs(60),
            max_retries: 5,
            stable_reset: Duration::from_secs(5),
        };
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(25));
            let _ = tx.send(SupervisorEvent::Stop);
        });

        let started = Instant::now();
        let err = run_blocking_supervisor(
            policy,
            Duration::from_secs(2),
            &rx,
            |_| -> Result<ActiveStream<()>, OpenFailure> {
                Err(OpenFailure {
                    action: RecoveryAction::Reconnect,
                    detail: "device unplugged".into(),
                })
            },
            |_| {},
        );
        let elapsed = started.elapsed();
        stopper.join().unwrap();

        assert!(err.is_none());
        assert!(
            elapsed < Duration::from_secs(1),
            "cancellation hung during backoff: {elapsed:?}"
        );
    }

    #[test]
    fn supervisor_fails_immediately_on_fatal_error_without_retrying() {
        let (_tx, rx) = mpsc::channel();
        let policy = BackoffPolicy {
            initial_delay: Duration::from_millis(50),
            max_delay: Duration::from_millis(200),
            max_retries: 5,
            stable_reset: Duration::from_secs(5),
        };
        let mut opens = 0usize;
        let err = run_blocking_supervisor(
            policy,
            Duration::from_secs(2),
            &rx,
            |_| -> Result<ActiveStream<()>, OpenFailure> {
                opens += 1;
                Err(OpenFailure {
                    action: RecoveryAction::Fatal,
                    detail: "PermissionDenied".into(),
                })
            },
            |_| {},
        );

        assert_eq!(opens, 1);
        assert_eq!(err.as_deref(), Some("PermissionDenied"));
    }

    #[test]
    fn supervisor_exhausts_bounded_retries_when_device_stays_gone() {
        let (_tx, rx) = mpsc::channel();
        let policy = BackoffPolicy {
            initial_delay: Duration::from_millis(5),
            max_delay: Duration::from_millis(10),
            max_retries: 3,
            stable_reset: Duration::from_secs(5),
        };
        let mut opens = 0usize;
        let err = run_blocking_supervisor(
            policy,
            Duration::from_secs(2),
            &rx,
            |_| -> Result<ActiveStream<()>, OpenFailure> {
                opens += 1;
                Err(OpenFailure {
                    action: RecoveryAction::Reconnect,
                    detail: "No default device".into(),
                })
            },
            |_| {},
        );

        // Initial attempt + 3 retries = 4 total open attempts.
        assert_eq!(opens, 4);
        assert!(
            err.as_deref()
                .is_some_and(|m| m.contains("recovery exhausted after 3 attempts")),
            "unexpected error: {err:?}"
        );
    }
}
