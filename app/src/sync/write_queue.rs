//! The write path's state machine (spec 3.5): Online, Offline with a
//! retry backoff, NeedsLogin (session gone, queue kept) and ReadOnly (the
//! kill switch after repeated unknown failures).
//!
//! Pure `rune::machine` style: `step` returns effects instead of doing them,
//! timers are `Attempt`-fenced events on the app clock.

use rune::machine::{Attempt, Effects, Seq};

/// The longest backoff step (5s, 15s, 45s, then capped).
const BACKOFF: [f64; 3] = [5.0, 15.0, 45.0];

/// Repeated unknown failures before the kill switch engages.
const UNKNOWN_STREAK_LIMIT: u32 = 3;

#[derive(Clone, Debug, PartialEq)]
pub enum WqState {
    Online,
    Offline { attempt: Attempt, due: f64, step: u8 },
    Throttled { attempt: Attempt, due: f64 },
    Retrying { step: u8, offline: bool },
    NeedsLogin,
    ReadOnly,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WqEvent {
    Queued,
    /// A batch finished. `count` transactions left the queue.
    Acked { count: usize },
    /// A batch failed.
    Failed {
        count: usize,
        /// Network/rate-limit: keep the queue, retry with backoff.
        retryable: bool,
        /// 401/403: reopen login, keep the queue.
        unauthorized: bool,
        now: f64,
    },
    /// The backoff timer fired for `attempt`.
    RetryDue { attempt: Attempt, now: f64 },
    RateLimited { now: f64 },
    Stuck,
    /// A fresh login re-established the session.
    LoginRestored,
    Logout,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WqEffect {
    /// Schedule the next retry (caller: `Tx::wake_at`).
    WakeAt(f64),
    /// Re-send everything still in the durable queue.
    ResendQueue,
    /// Engage the client kill switch and show the read-only banner.
    KillSwitch,
    ShowToast(&'static str),
}

/// The machine: mode plus the unknown-failure streak that drives the kill
/// switch, and the pending transaction count for the offline indicator.
#[derive(Default)]
pub struct Wq {
    pub state: WqState,
    pub pending: usize,
    pub unknown_streak: u32,
    seq: Seq,
}

impl Default for WqState {
    fn default() -> Self {
        WqState::Online
    }
}

impl Wq {
    pub fn step(&mut self, event: WqEvent) -> Effects<WqEffect> {
        match (&self.state, event) {
            (_, WqEvent::Stuck) => {
                self.state = WqState::ReadOnly;
                Effects::two(WqEffect::KillSwitch, WqEffect::ShowToast("Sync stopped — retry or discard changes"))
            }
            (_, WqEvent::Queued) => {
                self.pending += 1;
                Effects::none()
            }
            (WqState::Online | WqState::Offline { .. } | WqState::Throttled { .. } | WqState::Retrying { .. }, WqEvent::Acked { count }) => {
                self.pending = self.pending.saturating_sub(count);
                self.unknown_streak = 0;
                if matches!(self.state, WqState::Offline { .. } | WqState::Throttled { .. } | WqState::Retrying { .. }) {
                    self.state = WqState::Online;
                    Effects::one(WqEffect::ShowToast("Back online"))
                } else {
                    Effects::none()
                }
            }
            (WqState::Online | WqState::Offline { .. } | WqState::Throttled { .. } | WqState::Retrying { .. }, WqEvent::RateLimited { now }) => {
                let attempt = self.seq.next();
                let due = now + BACKOFF[0];
                self.state = WqState::Throttled { attempt, due };
                Effects::one(WqEffect::WakeAt(due))
            }
            (WqState::Retrying { step, .. }, WqEvent::Failed { retryable: true, now, .. }) => {
                let attempt = self.seq.next(); let step = (*step).saturating_add(1).min(BACKOFF.len() as u8 - 1);
                let due = now + BACKOFF[step as usize];
                self.state = WqState::Offline { attempt, due, step };
                Effects::one(WqEffect::WakeAt(due))
            }
            (WqState::Retrying { .. }, WqEvent::Failed { retryable: false, unauthorized: false, .. }) => Effects::none(),
            (WqState::Throttled { .. }, WqEvent::Failed { retryable: true, now, .. }) => {
                let attempt = self.seq.next(); let due = now + BACKOFF[0];
                self.state = WqState::Offline { attempt, due, step: 0 };
                Effects::one(WqEffect::WakeAt(due))
            }
            (WqState::Throttled { .. }, WqEvent::Failed { retryable: false, unauthorized: false, .. }) => Effects::none(),
            (WqState::Online, WqEvent::Failed { retryable: true, now, .. }) => {
                let attempt = self.seq.next();
                let due = now + BACKOFF[0];
                self.state = WqState::Offline { attempt, due, step: 0 };
                Effects::one(WqEffect::WakeAt(due))
            }
            (WqState::Offline { step, .. }, WqEvent::Failed { retryable: true, now, .. }) => {
                let attempt = self.seq.next();
                let next = (*step).saturating_add(1).min(BACKOFF.len() as u8 - 1);
                let due = now + BACKOFF[next as usize];
                self.state = WqState::Offline { attempt, due, step: next };
                Effects::one(WqEffect::WakeAt(due))
            }
            // An unknown failure while already offline still counts for the
            // kill switch but does not cancel the pending retry.
            (WqState::Offline { attempt, due, .. }, WqEvent::Failed { retryable: false, unauthorized: false, .. }) => {
                self.unknown_streak += 1;
                if self.unknown_streak >= UNKNOWN_STREAK_LIMIT {
                    self.state = WqState::ReadOnly;
                    return Effects::two(WqEffect::KillSwitch, WqEffect::ShowToast(
                        "The Notion API rejected repeated writes — switched to read-only",
                    ));
                }
                let _ = (attempt, due);
                Effects::none()
            }
            (WqState::Online, WqEvent::Failed { retryable: false, unauthorized: false, .. }) => {
                self.unknown_streak += 1;
                if self.unknown_streak >= UNKNOWN_STREAK_LIMIT {
                    self.state = WqState::ReadOnly;
                    return Effects::two(WqEffect::KillSwitch, WqEffect::ShowToast(
                        "The Notion API rejected repeated writes — switched to read-only",
                    ));
                }
                Effects::none()
            }
            (_, WqEvent::Failed { unauthorized: true, .. }) => {
                self.state = WqState::NeedsLogin;
                Effects::one(WqEffect::ShowToast("Session expired — log in again"))
            }
            (WqState::Offline { attempt, due, step }, WqEvent::RetryDue { attempt: a, now })
                if *attempt == a && now >= *due =>
            {
                self.state = WqState::Retrying { step: *step, offline: true };
                Effects::one(WqEffect::ResendQueue)
            }
            (WqState::Throttled { attempt, due }, WqEvent::RetryDue { attempt: a, now }) if *attempt == a && now >= *due => {
                self.state = WqState::Retrying { step: 0, offline: false };
                Effects::one(WqEffect::ResendQueue)
            },
            // A stale or early retry: nothing.
            (_, WqEvent::RetryDue { .. }) => Effects::none(),
            (WqState::NeedsLogin, WqEvent::LoginRestored) => {
                self.state = WqState::Online;
                self.unknown_streak = 0;
                Effects::one(WqEffect::ResendQueue)
            }
            (_, WqEvent::LoginRestored) => {
                self.unknown_streak = 0;
                Effects::none()
            }
            (_, WqEvent::Logout) => {
                self.state = WqState::Online;
                self.pending = 0;
                self.unknown_streak = 0;
                Effects::none()
            }
            // Writes do not flow in NeedsLogin/ReadOnly; counts stay.
            (WqState::NeedsLogin | WqState::ReadOnly, _) => Effects::none(),
        }
    }

    pub fn is_online(&self) -> bool {
        matches!(self.state, WqState::Online)
    }

    pub fn is_offline(&self) -> bool {
        matches!(self.state, WqState::Offline { .. } | WqState::Retrying { offline: true, .. })
    }

    pub fn is_read_only(&self) -> bool {
        matches!(self.state, WqState::ReadOnly)
    }

    pub fn needs_login(&self) -> bool {
        matches!(self.state, WqState::NeedsLogin)
    }

    /// The retry attempt currently scheduled, if any.
    pub fn scheduled(&self) -> Option<(Attempt, f64)> {
        match &self.state {
            WqState::Offline { attempt, due, .. } | WqState::Throttled { attempt, due } => Some((*attempt, *due)),
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "write_queue_tests.rs"]
mod tests;
