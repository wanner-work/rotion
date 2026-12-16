//! In-memory Notion records, rich text, CRDT operations and editor actions.

pub mod actions;
mod apply;
pub mod crdt;
mod operations;
mod records;
mod rich_text;

pub use actions::{Action, CaretHint, EditContext};
pub use crdt::{ClientId, CrdtText};
pub use operations::{Operation, Transaction, TransactionDebug, TransactionEnvelope};
pub use records::{Block, Collection, CollectionView, Pointer, Record, RecordMap, Space, SpaceView, Team};
pub use rich_text::{Mark, Segment, Span, format_date_mention, parse_segments};

#[derive(Debug, thiserror::Error)]
pub enum ModelError {
    #[error("record {0:?} was not loaded")]
    MissingRecord(Pointer),
    #[error("invalid text offset or range")]
    InvalidRange,
    #[error("unsupported or invalid CRDT: {0}")]
    Crdt(&'static str),
    #[error("invalid {0} operation")]
    InvalidOperation(String),
    #[error("action is unavailable here: {0}")]
    Unavailable(&'static str),
    /// The action has nothing to do here (e.g. outdenting a top-level block).
    /// Callers should treat it as a silent no-op rather than an error.
    #[error("nothing to do here: {0}")]
    NoOp(&'static str),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, ModelError>;

#[cfg(test)]
mod tests;
