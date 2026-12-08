//! Toasts: small state, root-mounted overlay (the opencode-rune status
//! toast pattern: explicit state, expiry as due times on the app clock,
//! poll retires them, and no timer runs while the stack is empty).

use notion_model::Operation;

/// What the optional toast action does.
#[derive(Clone, Debug)]
pub enum ToastAction {
    /// Undo an archive: inverse ops applied locally and sent as one undo
    /// transaction.
    UndoArchive { ops: Vec<Operation> },
    /// An error: "Report" opens a GitHub issue with the error and the steps before it.
    Report(Box<crate::report::Report>),
}

/// Error toasts stay longer than notes, so there is time to press "Report".
pub const ERROR_SECS: f64 = 10.0;

pub struct Toast {
    pub id: u64,
    pub message: String,
    pub action: Option<(String, ToastAction)>,
    /// App-clock seconds when the toast retires.
    pub due: f64,
}

#[derive(Default)]
pub struct Toasts {
    toasts: Vec<Toast>,
    next_id: u64,
}

impl Toasts {
    /// Shows a toast for a few seconds. A toast with the same message
    /// replaces the old one (resets its timer).
    pub fn show(
        &mut self,
        message: impl Into<String>,
        action: Option<(String, ToastAction)>,
        now: f64,
        secs: f64,
    ) -> u64 {
        let message = message.into();
        if let Some(existing) = self.toasts.iter_mut().find(|toast| toast.message == message) {
            existing.due = now + secs;
            return existing.id;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.toasts.push(Toast { id, message, action, due: now + secs });
        if self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
        id
    }

    /// An error toast with a "Report" button.
    pub fn report(&mut self, message: impl Into<String>, report: crate::report::Report, now: f64) -> u64 {
        self.show(message, Some(("Report".to_owned(), ToastAction::Report(Box::new(report)))), now, ERROR_SECS)
    }

    /// Drops toasts whose action `keep` rejects (e.g. an undo that went stale).
    pub fn retain_actions(&mut self, mut keep: impl FnMut(&ToastAction) -> bool) {
        self.toasts.retain(|toast| toast.action.as_ref().is_none_or(|(_, action)| keep(action)));
    }

    pub fn dismiss(&mut self, id: u64) {
        self.toasts.retain(|toast| toast.id != id);
    }

    /// Retires expired toasts; returns the earliest due time left (for
    /// Tx::wake_at).
    pub fn advance(&mut self, now: f64) -> Option<f64> {
        self.toasts.retain(|toast| toast.due > now);
        self.toasts.iter().map(|toast| toast.due).reduce(f64::min)
    }

    pub fn active(&self) -> &[Toast] {
        &self.toasts
    }

}