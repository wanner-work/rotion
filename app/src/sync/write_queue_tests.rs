use super::*;

#[test]
fn queued_and_acked_balance_the_pending_count() {
    let mut wq = Wq::default();
    wq.step(WqEvent::Queued);
    wq.step(WqEvent::Queued);
    assert_eq!(wq.pending, 2);
    wq.step(WqEvent::Acked { count: 2 });
    assert_eq!(wq.pending, 0);
    assert!(wq.is_online());
}

#[test]
fn network_failure_goes_offline_and_schedules_a_retry() {
    let mut wq = Wq::default();
    let effects = wq.step(WqEvent::Failed { count: 1, retryable: true, unauthorized: false, now: 10.0 });
    assert!(wq.is_offline());
    assert_eq!(effects, Effects::One(WqEffect::WakeAt(10.0 + BACKOFF[0])));

    // The retry fires: the queue is resent.
    let (attempt, _due) = wq.scheduled().unwrap();
    let effects = wq.step(WqEvent::RetryDue { attempt, now: 15.1 });
    assert_eq!(effects, Effects::One(WqEffect::ResendQueue));
    // Still offline until something acks.
    assert!(wq.is_offline());
}

#[test]
fn acking_brings_the_app_back_online() {
    let mut wq = Wq::default();
    wq.step(WqEvent::Failed { count: 1, retryable: true, unauthorized: false, now: 1.0 });
    let effects = wq.step(WqEvent::Acked { count: 1 });
    assert!(wq.is_online());
    assert_eq!(effects, Effects::One(WqEffect::ShowToast("Back online")));
}

#[test]
fn retry_backoff_grows() {
    let mut wq = Wq::default();
    wq.step(WqEvent::Failed { count: 1, retryable: true, unauthorized: false, now: 0.0 });
    wq.step(WqEvent::Failed { count: 1, retryable: true, unauthorized: false, now: 5.1 });
    wq.step(WqEvent::Failed { count: 1, retryable: true, unauthorized: false, now: 20.2 });
    let (_, due) = wq.scheduled().unwrap();
    assert!((due - 20.2 - BACKOFF[2]).abs() < 1e-9);
}

#[test]
fn stale_retry_attempts_do_nothing() {
    let mut wq = Wq::default();
    let effects = wq.step(WqEvent::Failed { count: 1, retryable: true, unauthorized: false, now: 0.0 });
    let due = effects
        .into_iter()
        .find_map(|effect| match effect {
            WqEffect::WakeAt(due) => Some(due),
            _ => None,
        })
        .expect("a wake effect");
    // An early retry: ignored.
    let effects = wq.step(WqEvent::RetryDue { attempt: Attempt(1), now: due - 1.0 });
    assert!(effects.is_empty());
    // An attempt from a previous schedule: ignored.
    let effects = wq.step(WqEvent::RetryDue { attempt: Attempt(7), now: due + 1.0 });
    assert!(effects.is_empty());
    assert!(wq.is_offline());
}

#[test]
fn unauthorized_keeps_the_queue_and_wants_a_login() {
    let mut wq = Wq::default();
    wq.step(WqEvent::Queued);
    wq.step(WqEvent::Failed { count: 1, retryable: false, unauthorized: true, now: 0.0 });
    assert!(wq.needs_login());
    assert_eq!(wq.pending, 1);
    // Writes while logged out are still counted but never sent.
    wq.step(WqEvent::Acked { count: 0 });
    assert!(wq.needs_login());

    // Login restored: resend everything.
    let effects = wq.step(WqEvent::LoginRestored);
    assert!(wq.is_online());
    assert_eq!(effects, Effects::One(WqEffect::ResendQueue));
}

#[test]
fn repeated_unknown_failures_engage_the_kill_switch() {
    let mut wq = Wq::default();
    for _ in 0..UNKNOWN_STREAK_LIMIT - 1 {
        wq.step(WqEvent::Failed { count: 1, retryable: false, unauthorized: false, now: 0.0 });
        assert!(!wq.is_read_only());
    }
    let effects = wq.step(WqEvent::Failed { count: 1, retryable: false, unauthorized: false, now: 0.0 });
    assert!(wq.is_read_only());
    assert!(effects.into_iter().any(|effect| effect == WqEffect::KillSwitch));

    // Acks clear the streak; the kill switch stays until logout.
    wq.step(WqEvent::Acked { count: 0 });
    assert!(wq.is_read_only());
    wq.step(WqEvent::Logout);
    assert!(wq.is_online());
    assert_eq!(wq.pending, 0);
}

#[test]
fn acks_reset_the_unknown_streak() {
    let mut wq = Wq::default();
    wq.step(WqEvent::Failed { count: 1, retryable: false, unauthorized: false, now: 0.0 });
    wq.step(WqEvent::Failed { count: 1, retryable: false, unauthorized: false, now: 1.0 });
    wq.step(WqEvent::Acked { count: 1 });
    wq.step(WqEvent::Failed { count: 1, retryable: false, unauthorized: false, now: 2.0 });
    wq.step(WqEvent::Failed { count: 1, retryable: false, unauthorized: false, now: 3.0 });
    // Only two in a row since the last ack: still online.
    assert!(!wq.is_read_only());
}

#[test]
fn logout_resets_everything() {
    let mut wq = Wq::default();
    wq.step(WqEvent::Queued);
    wq.step(WqEvent::Failed { count: 1, retryable: true, unauthorized: false, now: 0.0 });
    wq.step(WqEvent::Logout);
    assert!(wq.is_online());
    assert_eq!(wq.pending, 0);
}

#[test]
fn retry_is_scheduled_only_once_while_a_request_is_in_flight() {
    let mut wq = Wq::default();
    wq.step(WqEvent::Failed { count: 1, retryable: true, unauthorized: false, now: 0.0 });
    let (attempt, due) = wq.scheduled().unwrap();
    assert_eq!(wq.step(WqEvent::RetryDue { attempt, now: due }), Effects::One(WqEffect::ResendQueue));
    assert!(wq.scheduled().is_none());
    assert!(wq.step(WqEvent::RetryDue { attempt, now: due + 1.0 }).is_empty());
}

#[test]
fn rate_limiting_does_not_claim_the_network_is_offline() {
    let mut wq = Wq::default();
    wq.step(WqEvent::RateLimited { now: 0.0 });
    assert!(!wq.is_offline());
    let (attempt, due) = wq.scheduled().unwrap();
    wq.step(WqEvent::RetryDue { attempt, now: due });
    assert!(!wq.is_offline());
    assert!(wq.scheduled().is_none());
}
