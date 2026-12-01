use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::Pointer;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Operation {
    pub pointer: Pointer,
    pub path: Vec<String>,
    pub command: String,
    pub args: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub op_version: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub additional_updated_pointers: Vec<Pointer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_property_value_expected_versions: Option<Value>,
}

impl Operation {
    pub fn new(pointer: Pointer, path: &[&str], command: impl Into<String>, args: Value) -> Self {
        Self { pointer, path: path.iter().map(|part| (*part).into()).collect(), command: command.into(),
            args, op_version: None, additional_updated_pointers: Vec::new(),
            block_property_value_expected_versions: None }
    }

    /// One text operation per slice (deleteText / annotations over several slices).
    pub fn texts(pointer: &Pointer, command: &str, args: Vec<Value>) -> Vec<Self> {
        args.into_iter().map(|args| Self::text(pointer.clone(), command, args)).collect()
    }

    pub fn text(pointer: Pointer, command: impl Into<String>, args: Value) -> Self {
        let mut op = Self::new(pointer, &[], command, args);
        op.op_version = Some(2);
        op
    }

    pub fn update(pointer: Pointer, args: Value) -> Self {
        Self::new(pointer, &[], "update", args)
    }

    pub fn touch(pointer: Pointer, user_id: &str, time_ms: u64) -> Self {
        Self::update(pointer, json!({
            "last_edited_time": time_ms, "last_edited_by_id": user_id, "last_edited_by_table": "notion_user",
        }))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransactionDebug {
    pub user_action: String,
    #[serde(default)]
    pub client_commit_time_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transaction {
    pub id: String,
    pub space_id: String,
    pub debug: TransactionDebug,
    pub operations: Vec<Operation>,
    /// Set on revision transactions (undo/redo). Captures redact the boolean
    /// itself, so the value is unverified and assumed `true` (J4, 16).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_undo_transaction: Option<bool>,
}

impl Transaction {
    pub fn new(space_id: impl Into<String>, user_action: impl Into<String>, time_ms: u64,
        operations: Vec<Operation>,
    ) -> Self {
        Self { id: Uuid::new_v4().to_string(), space_id: space_id.into(),
            debug: TransactionDebug { user_action: user_action.into(), client_commit_time_ms: time_ms },
            operations, is_undo_transaction: None }
    }

    pub fn undo(space_id: &str, user_id: &str, time_ms: u64, mut operations: Vec<Operation>) -> Self {
        let mut edited = Vec::new();
        for op in &operations {
            if op.pointer.table == "block" && !edited.contains(&op.pointer) {
                edited.push(op.pointer.clone());
            }
        }
        operations.extend(edited.into_iter().map(|pointer| Operation::touch(pointer, user_id, time_ms)));
        Self::new(space_id, "revisionActions.performUndoRedoRevisionTransaction", time_ms, operations)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransactionEnvelope {
    pub request_id: String,
    pub transactions: Vec<Transaction>,
}

impl TransactionEnvelope {
    pub fn new(transactions: Vec<Transaction>) -> Self {
        Self { request_id: Uuid::new_v4().to_string(), transactions }
    }
}
