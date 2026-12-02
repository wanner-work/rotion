//! Turning API responses into record-map changes and store writes.
//!
//! Notion nests record values twice (`value.value`); `RecordMap`'s own
//! merge already handles that shape. This layer answers the two questions
//! the UI needs per response: *did anything actually change* (so `poll`
//! can stay quiet and the UI can bump the tracked version only on real
//! changes), and *what should be persisted*.

use notion_model::RecordMap;
use notion_store::RecordInput;
use serde_json::Value;

/// One incoming record that is newer than what the map holds.
pub struct Incoming {
    pub table: String,
    pub id: String,
    pub space_id: Option<String>,
    pub version: i64,
    pub json: String,
}

/// Every record-map-shaped object inside `response`:
///
/// - a normal response: its `recordMap` (or the bare object itself);
/// - `getSpacesInitial`: one record map per entry under `users`.
pub fn record_maps(response: &Value) -> Vec<&Value> {
    if let Some(users) = response.get("users").and_then(|u| u.as_object()) {
        return users.values().map(|user| user as &Value).collect();
    }
    match response.get("recordMap") {
        Some(map) => vec![map],
        None if response.as_object().is_some_and(|o| !o.is_empty()) => vec![response],
        None => Vec::new(),
    }
}

/// The records in `map` (one record-map-shaped object) that are new or
/// newer than what `records` already holds.
pub fn changed(records: &RecordMap, map: &Value) -> Vec<Incoming> {
    let mut incoming = Vec::new();
    let Some(tables) = map.as_object() else { return incoming };
    for (table, rows) in tables {
        let Some(rows) = rows.as_object() else { continue };
        for (id, entry) in rows {
            let Some(layer) = entry.get("value") else { continue };
            let value = layer.get("value").filter(|_| {
                layer.get("role").is_some() || layer.as_object().is_some_and(|m| m.len() == 1)
            }).unwrap_or(layer);
            let version = value["version"].as_i64().unwrap_or_default();
            let stale = records
                .get(table, id)
                .is_some_and(|old| old.version >= version.max(0) as u64);
            if stale || !value.is_object() {
                continue;
            }
            incoming.push(Incoming {
                table: table.clone(),
                id: id.clone(),
                space_id: entry["spaceId"].as_str().map(str::to_owned),
                version: version,
                json: serde_json::to_string(value).unwrap_or_default(),
            });
        }
    }
    incoming
}

/// Ignore records with unacknowledged local operations. This preserves the
/// optimistic state until the write has settled; unrelated records still merge.
pub fn merge_changed_protected(
    records: &mut RecordMap,
    response: &Value,
    protected: &rustc_hash::FxHashSet<(String, String)>,
) -> Vec<RecordInput> {
    let mut inputs = Vec::new();
    for map in record_maps(response) {
        let mut filtered = map.clone();
        if let Some(tables) = filtered.as_object_mut() {
            for (table, rows) in tables {
                if let Some(rows) = rows.as_object_mut() {
                    rows.retain(|id, _| !protected.contains(&(table.clone(), id.clone())));
                }
            }
        }
        inputs.extend(merge_changed(records, &filtered));
    }
    inputs
}

/// Cache rebuild: every record in `response` replaces the local one whatever its version,
/// except `protected` records (unacknowledged local writes). Returns the persistable inputs.
pub fn replace_protected(
    records: &mut RecordMap,
    response: &Value,
    protected: &rustc_hash::FxHashSet<(String, String)>,
) -> Vec<RecordInput> {
    let mut inputs = Vec::new();
    for map in record_maps(response) {
        let Some(tables) = map.as_object() else { continue };
        for (table, rows) in tables {
            let Some(rows) = rows.as_object() else { continue };
            for (id, entry) in rows {
                if protected.contains(&(table.clone(), id.clone())) {
                    continue;
                }
                let Some(layer) = entry.get("value") else { continue };
                let value = layer.get("value").filter(|_| {
                    layer.get("role").is_some() || layer.as_object().is_some_and(|m| m.len() == 1)
                }).unwrap_or(layer);
                if !value.is_object() {
                    continue;
                }
                let version = value["version"].as_u64().or_else(|| layer["version"].as_u64()).unwrap_or_default();
                let role = layer["role"].as_str().or_else(|| entry["role"].as_str()).map(str::to_owned);
                let space_id = entry["spaceId"].as_str().map(str::to_owned).or_else(|| value["space_id"].as_str().map(str::to_owned));
                // `insert` keeps a newer local version; a rebuild replaces it regardless.
                records.remove(table, id);
                records.insert(
                    notion_model::Pointer::new(table.clone(), id.clone(), space_id.clone()),
                    notion_model::Record { value: value.clone(), version, role },
                );
                let mut input = RecordInput::new(table.clone(), id.clone(), version as i64, serde_json::to_string(value).unwrap_or_default());
                if let Some(space_id) = space_id {
                    input = input.with_space_id(space_id);
                }
                inputs.push(input);
            }
        }
    }
    inputs
}

/// Merges every record map in `response` that carries newer records.
/// Returns the persistable inputs for exactly the merged records; empty
/// when nothing changed.
pub fn merge_changed(records: &mut RecordMap, response: &Value) -> Vec<RecordInput> {
    let mut inputs: Vec<RecordInput> = Vec::new();
    for map in record_maps(response) {
        let incoming = changed(records, map);
        if incoming.is_empty() {
            continue;
        }
        // Only merge responses that actually carry something new, so the
        // tracked version bumps on real changes only.
        records.merge_response(map);
        for record in incoming {
            let mut input = RecordInput::new(record.table, record.id, record.version, record.json);
            if let Some(space_id) = record.space_id {
                input = input.with_space_id(space_id);
            }
            inputs.push(input);
        }
    }
    inputs
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn detects_newer_versions_only() {
        let mut records = RecordMap::new();
        let first = json!({ "recordMap": { "block": { "a": {
            "value": { "value": { "id": "a", "version": 4, "type": "page" } }
        } } } });
        let inputs = merge_changed(&mut records, &first);
        assert_eq!(inputs.len(), 1);
        assert_eq!(inputs[0].id, "a");
        assert_eq!(inputs[0].version, 4);

        // Same version again: nothing.
        let inputs = merge_changed(&mut records, &first);
        assert!(inputs.is_empty());

        // Older: ignored.
        let older = json!({ "recordMap": { "block": { "a": {
            "value": { "value": { "id": "a", "version": 2, "type": "page" } }
        } } } });
        assert!(merge_changed(&mut records, &older).is_empty());

        // Newer: merged.
        let newer = json!({ "recordMap": { "block": { "a": {
            "value": { "value": { "id": "a", "version": 9, "type": "page", "alive": false } }
        } } } });
        assert_eq!(merge_changed(&mut records, &newer).len(), 1);
        assert_eq!(records.get("block", "a").unwrap().version, 9);
    }

    #[test]
    fn handles_get_spaces_initial_shape() {
        let mut records = RecordMap::new();
        let response = json!({
            "users": { "user-1": { "space": { "s1": { "value": { "value": { "id": "s1", "version": 1, "name": [["Lab"]] } } } } } },
            "fanoutData": [],
        });
        let inputs = merge_changed(&mut records, &response);
        assert_eq!(inputs.len(), 1);
        assert!(records.get("space", "s1").is_some());
    }

    #[test]
    fn bare_record_maps_merge() {
        let mut records = RecordMap::new();
        let bare = json!({ "block": { "b": { "value": { "value": { "id": "b", "version": 1 } } } } });
        assert_eq!(merge_changed(&mut records, &bare).len(), 1);
    }
}
