//! Value types passed between the store and its callers.
//!
//! The store persists Notion records as raw JSON text plus a monotonic version number, so it
//! has no knowledge of the record schema and never parses the JSON. This keeps the crate
//! independent of the other notion-* crates.

/// One stored record: a Notion record-map entry serialized to JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordRow {
    pub table_name: String,
    pub id: String,
    pub space_id: Option<String>,
    pub version: i64,
    pub value_json: String,
    /// Milliseconds since the Unix epoch when the row was last written.
    pub updated_at: i64,
}

/// A record to upsert into the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordInput {
    pub table_name: String,
    pub id: String,
    pub space_id: Option<String>,
    pub version: i64,
    pub value_json: String,
}

impl RecordInput {
    pub fn new(
        table_name: impl Into<String>,
        id: impl Into<String>,
        version: i64,
        value_json: impl Into<String>,
    ) -> Self {
        Self {
            table_name: table_name.into(),
            id: id.into(),
            space_id: None,
            version,
            value_json: value_json.into(),
        }
    }

    pub fn with_space_id(mut self, space_id: impl Into<String>) -> Self {
        self.space_id = Some(space_id.into());
        self
    }
}

/// One not-yet-acknowledged write-queue transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueRow {
    pub seq: i64,
    pub tx_json: String,
    pub created_at: i64,
    pub attempts: i64,
    pub last_error: Option<String>,
    /// "pending" or "failed".
    pub state: String,
}

/// A block's toggle state (open/collapsed), stored per user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToggleEntry {
    pub block_id: String,
    pub open: bool,
}
