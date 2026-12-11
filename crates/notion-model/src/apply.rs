use rustc_hash::FxHashMap;
use serde_json::{Map, Value, json};

use crate::actions::{EditContext, PARENT_TOUCH_INTERVAL_MS};
use crate::crdt::{ItemId, ItemRef};
use crate::{ClientId, CrdtText, ModelError, Operation, Pointer, Record, RecordMap, Result, Transaction};

impl RecordMap {
    /// Apply atomically. The server version stays unchanged for optimistic edits.
    pub fn apply_transaction(&mut self, transaction: &Transaction) -> Result<()> {
        self.apply_transactions(std::iter::once(transaction))
    }

    pub fn apply_transactions<'a>(&mut self, transactions: impl IntoIterator<Item = &'a Transaction>) -> Result<()> {
        let mut staged = Staged::new(self, None);
        for transaction in transactions {
            staged.apply(&transaction.operations)?;
        }
        for ((table, id), record) in staged.changed {
            self.replace(table, id, record);
        }
        Ok(())
    }

    pub fn inverse_transactions<'a>(
        &self, transactions: impl IntoIterator<Item = &'a Transaction>, client: &ClientId,
    ) -> Result<Vec<Operation>> {
        let mut staged = Staged::new(self, Some(client));
        let mut steps = Vec::new();
        for transaction in transactions {
            steps.push(staged.apply(&transaction.operations)?);
        }
        Ok(steps.into_iter().rev().flatten().collect())
    }

    pub fn apply_operations(&mut self, operations: &[Operation]) -> Result<()> {
        let mut staged = Staged::new(self, None);
        staged.apply(operations)?;
        for ((table, id), record) in staged.changed {
            self.replace(table, id, record);
        }
        Ok(())
    }

    /// Build inverse operations from the current state. Use a fresh undo client
    /// if the inverse will be stored for later use, so counters cannot be reused.
    pub fn inverse_operations(&self, operations: &[Operation], client: &ClientId) -> Result<Vec<Operation>> {
        Staged::new(self, Some(client)).apply(operations)
    }

    /// Build an undo/redo transaction with the captured shape (J4): apply the
    /// previously derived inverse `operations` to this map, then close the
    /// transaction with last-edited touches. Deriving the opposite of the
    /// returned transaction's operations is the next undo/redo step.
    pub fn undo_transaction(&mut self, operations: &[Operation], context: &EditContext) -> Result<Transaction> {
        let undo_client = ClientId::new();
        let mut staged = Staged::new(self, Some(&undo_client));
        staged.apply(operations)?;
        let touches = staged.trailing_touches(operations, context)?;
        staged.apply(&touches)?;
        for ((table, id), record) in staged.changed {
            self.replace(table, id, record);
        }
        let mut operations = operations.to_vec();
        operations.extend(touches);
        let mut transaction = Transaction::new(&context.space_id,
            "revisionActions.performUndoRedoRevisionTransaction", context.time_ms, operations);
        transaction.is_undo_transaction = Some(true);
        Ok(transaction)
    }

    /// Apply and derive a redo/undo counterpart from the exact state being edited.
    pub fn apply_with_inverse(&mut self, operations: &[Operation], client: &ClientId) -> Result<Vec<Operation>> {
        let mut staged = Staged::new(self, Some(client));
        let inverse = staged.apply(operations)?;
        for ((table, id), record) in staged.changed {
            self.replace(table, id, record);
        }
        Ok(inverse)
    }
}

struct Staged<'a> {
    base: &'a RecordMap,
    changed: FxHashMap<(String, String), Record>,
    client: Option<&'a ClientId>,
}

impl<'a> Staged<'a> {
    fn new(base: &'a RecordMap, client: Option<&'a ClientId>) -> Self {
        Self { base, changed: FxHashMap::default(), client }
    }

    fn edit(&mut self, pointer: &Pointer) -> Result<&mut Record> {
        let key = (pointer.table.clone(), pointer.id.clone());
        match self.changed.entry(key) {
            std::collections::hash_map::Entry::Occupied(entry) => Ok(entry.into_mut()),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let record = self.base.record(pointer).ok_or_else(|| ModelError::MissingRecord(pointer.clone()))?;
                Ok(entry.insert(record.clone()))
            }
        }
    }

    fn apply(&mut self, operations: &[Operation]) -> Result<Vec<Operation>> {
        let mut inverse = Vec::new();
        for op in operations {
            let mut step = match op.command.as_str() {
                "set" | "update" | "updateBlockPropertyValue" | "updateCollectionPropertySchema" => self.primitive(op)?,
                "listBefore" | "listAfter" | "listRemove" | "insertChildrenAfter" => self.list(op)?,
                "setParent" => self.set_parent(op)?,
                "moveToPrivate" => self.move_private(op)?,
                "insertText" | "deleteText" | "splitText" | "addAnnotation" | "removeAnnotation" => self.text(op)?,
                "moveTextSlice" | "moveTextSliceIntoBlock" => self.move_text(op)?,
                _ => return Err(invalid(op)),
            };
            step.reverse();
            inverse.extend(step);
        }
        inverse.reverse();
        Ok(inverse)
    }

    fn primitive(&mut self, op: &Operation) -> Result<Vec<Operation>> {
        let (command, args) = match op.command.as_str() {
            "updateBlockPropertyValue" | "updateCollectionPropertySchema" => (
                op.args["primitiveOp"]["command"].as_str().ok_or_else(|| invalid(op))?,
                &op.args["primitiveOp"]["args"],
            ),
            _ => (op.command.as_str(), &op.args),
        };
        let track = self.client.is_some();
        if command == "set" && op.path.is_empty() {
            if !args.is_object() { return Err(invalid(op)); }
            let key = (op.pointer.table.clone(), op.pointer.id.clone());
            let previous = self.changed.get(&key).or_else(|| self.base.record(&op.pointer));
            let mut record = Record::new(args.clone(), previous.and_then(|r| r.role.clone()));
            // Legacy block sets are upgraded server-side; mirror that locally.
            if op.pointer.table == "block" && record.value.get("crdt_data").is_none()
                && args.get("id").is_some() && args.get("type").is_some() {
                record.value["crdt_data"] = CrdtText::for_block_property(&op.pointer.id, "title").to_data();
                record.value["crdt_format_version"] = json!(1);
            }
            record.version = record.version.max(previous.map_or(0, |r| r.version));
            // Space is metadata, even on a primitive set without space_id.
            if record.space_id().is_none() && let Some(space_id) = &op.pointer.space_id {
                record.value["space_id"] = json!(space_id);
            }
            let inverse = if track {
                vec![match previous {
                    Some(old) => reissue(op, "set", old.value.clone()),
                    None => Operation::update(op.pointer.clone(), json!({ "alive": false })),
                }]
            } else { Vec::new() };
            self.changed.insert(key, record);
            return Ok(inverse);
        }

        let option_names: std::collections::HashMap<String, String> = if matches!(command, "addSelectOptionAfter" | "removeSelectOption") {
            self.base.record(&op.pointer)
                .and_then(|r| r.value["parent_id"].as_str())
                .and_then(|id| self.base.get("collection", id))
                .and_then(|r| r.value["schema"][op.path.last().map(String::as_str).unwrap_or_default()]["options"].as_array())
                .into_iter().flatten().filter_map(|o| Some((o["id"].as_str()?.to_owned(), o["value"].as_str()?.to_owned()))).collect()
        } else { std::collections::HashMap::new() };
        let record = self.edit(&op.pointer)?;
        let old = at_path(&record.value, &op.path);
        // Database value primitives preserve the captured wire operation while
        // reducing to a whole-value set in the local record map and undo.
        let reduced = match command {
            "addSelectOptionAfter" | "removeSelectOption" => {
                let mut options: Vec<String> = old.as_array().into_iter().flatten()
                    .filter_map(|s| s[0].as_str()).flat_map(|s| s.split(','))
                    .map(str::trim).filter(|s| !s.is_empty()).map(|s| option_names.get(s).cloned().unwrap_or_else(|| s.to_owned())).collect();
                let option = args["option"].as_str().ok_or_else(|| invalid(op))?;
                options.retain(|s| s != option);
                if command == "addSelectOptionAfter" {
                    let index = args["after"].as_str().and_then(|a| options.iter().position(|s| s == a)).map(|i| i+1).unwrap_or(options.len());
                    options.insert(index, option.into());
                }
                Some(if options.is_empty() { json!([]) } else { json!([[options.join(",")]]) })
            }
            "addPersonAfter" | "removePerson" => {
                let id = args["pointer"]["id"].as_str().ok_or_else(|| invalid(op))?;
                let mut people: Vec<Value> = old.as_array().into_iter().flatten().filter(|s| s[1][0][1] != id).cloned().collect();
                if command == "addPersonAfter" {
                    if !people.is_empty() { people.push(json!([","])); }
                    people.push(json!(["‣", [["u", id]]]));
                }
                people.retain(|s| s[0] != ",");
                Some(Value::Array(people))
            }
            "keyedObjectListAfter" if op.command == "updateCollectionPropertySchema" => {
                let mut list = old.as_array().cloned().unwrap_or_default();
                list.retain(|v| v["id"] != args["value"]["id"]);
                list.push(args["value"].clone());
                Some(Value::Array(list))
            }
            _ => None,
        };
        let (command, args) = if let Some(value) = &reduced { ("set", value) } else { (command, args) };
        // Touches are inverted too: captured undo transactions first restore
        // the pre-transaction last_edited values, then replay the content inverse.
        let inverse = if track {
            vec![match command {
                "set" => reissue(op, "set", old.clone()),
                "update" => {
                    let fields = args.as_object().ok_or_else(|| invalid(op))?;
                    let restore = fields.keys().map(|key| (key.clone(), old[key].clone())).collect();
                    reissue(op, "update", Value::Object(restore))
                }
                _ => return Err(invalid(op)),
            }]
        } else { Vec::new() };
        let value = at_path_mut(&mut record.value, &op.path).ok_or_else(|| invalid(op))?;
        match command {
            "set" => *value = args.clone(),
            "update" => patch_object(value, args).ok_or_else(|| invalid(op))?,
            _ => return Err(invalid(op)),
        }
        if op.path.is_empty() {
            record.version = record.version.max(record.value["version"].as_u64().unwrap_or_default());
        }
        Ok(inverse)
    }

    fn list(&mut self, op: &Operation) -> Result<Vec<Operation>> {
        let track = self.client.is_some();
        let children = op.command == "insertChildrenAfter";
        let ids: Vec<&Value> = if children {
            op.args["ids"].as_array().ok_or_else(|| invalid(op))?.iter().collect()
        } else {
            vec![&op.args["id"]]
        };
        if ids.iter().any(|id| !id.is_string()) { return Err(invalid(op)); }
        let record = self.edit(&op.pointer)?;
        let list = at_path_mut(&mut record.value, &op.path).and_then(as_array_mut).ok_or_else(|| invalid(op))?;
        let mut inverse = Vec::new();
        for id in &ids {
            if let Some(index) = list.iter().position(|existing| existing == *id) {
                if track {
                    inverse.push(restore_list_position(op, id, list, index));
                }
                list.remove(index);
            } else if track && op.command != "listRemove" {
                inverse.push(reissue(op, "listRemove", json!({ "id": id })));
            }
        }
        if op.command != "listRemove" {
            let before = op.command == "listBefore";
            let anchor = &op.args[if before { "before" } else { "after" }];
            let index = if let Some(index) = list.iter().position(|item| item == anchor) {
                index + usize::from(!before)
            } else if before { 0 } else { list.len() };
            list.splice(index..index, ids.iter().map(|id| (*id).clone()));
        }
        if children {
            for id in ids {
                let child = Pointer::new("block", id.as_str().unwrap(), op.pointer.space_id.clone());
                let args = json!({ "parent_id": op.pointer.id, "parent_table": op.pointer.table, "alive": true });
                let changes = self.primitive(&Operation::update(child, args))?;
                inverse.splice(0..0, changes);
            }
        }
        // The group is undone in reverse: if B's original anchor was A,
        // restoring A first guarantees that B's anchor is available.
        let child_ops = if children { inverse.len().saturating_sub(op.args["ids"].as_array().map_or(0, Vec::len)) } else { 0 };
        inverse[child_ops..].reverse();
        Ok(inverse)
    }

    fn set_parent(&mut self, op: &Operation) -> Result<Vec<Operation>> {
        let parent_id = op.args["parentId"].as_str().ok_or_else(|| invalid(op))?;
        let parent_table = op.args["parentTable"].as_str().ok_or_else(|| invalid(op))?;
        self.primitive(&Operation::update(op.pointer.clone(), json!({
            "parent_id": parent_id, "parent_table": parent_table, "alive": true,
        })))
    }

    fn move_private(&mut self, op: &Operation) -> Result<Vec<Operation>> {
        let pointer: Pointer = serde_json::from_value(op.args["spaceViewPointer"].clone())?;
        let space_id = pointer.space_id.as_deref().or(op.pointer.space_id.as_deref()).ok_or_else(|| invalid(op))?;
        let old = self.edit(&op.pointer)?.value.clone();
        let mut inverse = Vec::new();
        if let Some(parent_id) = old["parent_id"].as_str() {
            let table = old["parent_table"].as_str().unwrap_or("block");
            let parent = Pointer::new(table, parent_id, op.pointer.space_id.clone());
            if self.base.record(&parent).is_some() && table == "block" {
                inverse.extend(self.list(&Operation::new(parent, &["content"], "listRemove", json!({ "id": op.pointer.id })))?);
            }
        }
        inverse.splice(0..0, self.primitive(&Operation::update(op.pointer.clone(), json!({
            "parent_id": space_id, "parent_table": "space", "alive": true,
            "nav_parent_id": space_id, "nav_parent_table": "space",
        })))?);
        if self.base.record(&pointer).is_some() {
            let changes = self.list(&Operation::new(pointer, &["private_pages"], "listAfter", json!({ "id": op.pointer.id })))?;
            inverse.splice(0..0, changes);
        }
        Ok(inverse)
    }

    fn text(&mut self, op: &Operation) -> Result<Vec<Operation>> {
        let client = self.client;
        // Undo marker/reinsertion allocation shares the same Lamport clock
        // as every loaded slice of this text instance.
        // Without cloning: read the other slices of the same text instances by reference.
        let floor = match self.changed.get(&(op.pointer.table.clone(), op.pointer.id.clone()))
            .or_else(|| self.base.record(&op.pointer))
            .and_then(|r| CrdtText::from_data(&r.value["crdt_data"]).ok())
        {
            Some(mut probe) if probe.is_nested() && client.is_some() => {
                for (table, _, record) in self.base.iter() {
                    if table == "block" { probe.observe_property(&record.value["crdt_data"]["title"]); }
                }
                for record in self.changed.values() { probe.observe_property(&record.value["crdt_data"]["title"]); }
                probe.counter_floor()
            }
            _ => 1,
        };
        let record = self.edit(&op.pointer)?;
        let mut text = load_text(record, &op.args)?;
        text.raise_counter_floor(floor);
        let inverse = match op.command.as_str() {
            "insertText" => {
                text.apply_insert(&op.args)?;
                if client.is_some() {
                    let id = serde_json::from_value(op.args["id"].clone())?;
                    let length = op.args["content"].as_str().ok_or_else(|| invalid(op))?.encode_utf16().count();
                    vec![Operation::text(op.pointer.clone(), "deleteText", CrdtText::delete_args_like(&op.args, vec![(id, length as u64)]))]
                } else { Vec::new() }
            }
            "deleteText" => {
                let before = client.map(|_| text.clone());
                text.apply_delete(&op.args)?;
                if let Some((client, before)) = client.zip(before) {
                    let mut restored = text.clone();
                    before.restore_deleted(&mut restored, client, &op.args)?.into_iter().map(|args| {
                        let command = args["type"].as_str().unwrap().to_owned();
                        Operation::text(op.pointer.clone(), command, args)
                    }).collect()
                } else { Vec::new() }
            }
            "splitText" => {
                text.apply_split(&op.args)?;
                Vec::new() // A boundary alone has no visible change; the move is invertible.
            }
            "addAnnotation" => {
                text.apply_annotation(&op.args)?;
                if let Some(client) = client {
                    // Undo of an add is a captured-shape removeAnnotation with a
                    // fresh marker id over the same anchors (J4).
                    let args = text.remove_annotation_args(client, &op.args)?;
                    vec![Operation::text(op.pointer.clone(), "removeAnnotation", args)]
                } else { Vec::new() }
            }
            "removeAnnotation" => {
                // Undo of a remove is an addAnnotation with a fresh id restoring
                // the removed annotation (J4: redo re-adds with a new id).
                let redo = if let Some(client) = client {
                    Some(Operation::text(op.pointer.clone(), "addAnnotation",
                        text.add_annotation_args_for_remove(client, &op.args)?))
                } else { None };
                text.apply_remove_annotation(&op.args)?;
                redo.into_iter().collect()
            }
            _ => return Err(invalid(op)),
        };
        store_text(record, &text);
        Ok(inverse)
    }

    fn move_text(&mut self, op: &Operation) -> Result<Vec<Operation>> {
        let id = op.args["targetBlockId"].as_str().ok_or_else(|| invalid(op))?;
        if id == op.pointer.id { return Err(invalid(op)); }
        let target_pointer = Pointer::new("block", id, op.pointer.space_id.clone());
        let x = op.args["textInstanceId"].as_str().ok_or_else(|| invalid(op))?.to_owned();
        let start: ItemId = serde_json::from_value(op.args["textSliceStartItemId"].clone())?;
        let merge = op.command == "moveTextSlice";
        let mut source = load_text(self.edit(&op.pointer)?, &json!({ "textInstanceId": x }))?;
        let mut target = if merge {
            load_text(self.edit(&target_pointer)?, &json!({ "textInstanceId": op.args["targetTextInstanceId"] }))?
        } else {
            load_text(self.edit(&target_pointer)?, &Value::Null)?
        };
        let before = source.len();
        let source_before = source.clone();
        let target_before = target.len();
        if merge {
            let target_x = op.args["targetTextInstanceId"].as_str().ok_or_else(|| invalid(op))?;
            let end: ItemRef = serde_json::from_value(op.args["targetTextSliceEndItemId"].clone())?;
            source.apply_merge(&x, &start, &mut target, target_x, &end)?;
        } else {
            source.apply_move_into(&x, &start, &mut target)?;
        }
        let moved_len = before - source.len();
        store_text(self.edit(&target_pointer)?, &target);
        store_text(self.edit(&op.pointer)?, &source);

        if let Some(client) = self.client && moved_len > 0 {
            if merge {
                // Undo of a merge copies the text back instead of moving the merged slice:
                // its start split exists twice (also as the trailing boundary left in the
                // restored block), so Notion resolves a move of it to the restored block
                // itself and rejects it ("Source text slice tree node should not be the
                // same as the target node").
                if let Some(ops) = self.copy_back(client, &op.pointer, &target_pointer, &source_before, &source, &target, target_before) {
                    return Ok(ops);
                }
                let args = json!({
                    "textInstanceId": x, "textSliceStartItemId": start,
                    "sourceSearchLabel": op.args["sourceSearchLabel"], "targetBlockId": op.pointer.id,
                });
                return Ok(vec![Operation::text(target_pointer, "moveTextSliceIntoBlock", args)]);
            }
            // Undo of an Enter split merges the new block back.
            let mut back = target.clone();
            let mut into = source.clone();
            let (split, args) = back.merge_into(client, &op.pointer.id, &mut into)?;
            return Ok(vec![Operation::text(target_pointer.clone(), "splitText", split),
                Operation::text(target_pointer, "moveTextSlice", args)]);
        }
        Ok(Vec::new())
    }
}

impl<'a> Staged<'a> {
    /// Inverse of a merge as plain text operations: delete the merged text where it
    /// landed (its items have unique ids) and type it, with its formatting, into the
    /// restored block's own start slice. `None` when the merged text is not exactly the
    /// source's whole text at the end of the target.
    #[allow(clippy::too_many_arguments)]
    fn copy_back(
        &self, client: &ClientId, source_pointer: &Pointer, target_pointer: &Pointer,
        source_before: &CrdtText, source_after: &CrdtText, target_after: &CrdtText, target_before: usize,
    ) -> Option<Vec<Operation>> {
        let moved = source_before.visible_text();
        if !source_after.is_empty() || target_after.visible_text().get(target_before..) != Some(moved.as_str()) {
            return None;
        }
        let mut landed = target_after.clone();
        let mut ops = Operation::texts(target_pointer, "deleteText",
            landed.delete_text(target_before..target_before + moved.len()).ok()?);
        let mut restored = source_after.clone();
        // Lamport: above every counter of the moved items, which now live in the target.
        restored.raise_counter_floor(target_after.next_counter(client));
        for (table, _, record) in self.base.iter() {
            if table == "block" { restored.observe_property(&record.value["crdt_data"]["title"]); }
        }
        ops.push(Operation::text(source_pointer.clone(), "insertText", restored.insert_text(client, 0, &moved).ok()?));
        for span in source_before.spans() {
            ops.extend(Operation::texts(source_pointer, "addAnnotation",
                restored.add_annotation(client, span.range, &span.mark).ok()?));
        }
        Some(ops)
    }

    /// The last-edited touches closing an undo/redo transaction (J4): records
    /// with content operations are always touched; records that only carry
    /// metadata restores are touched when their time is stale.
    fn trailing_touches(&self, operations: &[Operation], context: &EditContext) -> Result<Vec<Operation>> {
        let mut pointers: Vec<Pointer> = Vec::new();
        let mut content: Vec<Pointer> = Vec::new();
        for op in operations.iter().filter(|op| op.pointer.table == "block") {
            if !pointers.contains(&op.pointer) {
                pointers.push(op.pointer.clone());
            }
            if !is_touch(op) && !content.contains(&op.pointer) {
                content.push(op.pointer.clone());
            }
        }
        let mut touches = Vec::new();
        for pointer in pointers {
            let record = self.changed.get(&(pointer.table.clone(), pointer.id.clone()))
                .or_else(|| self.base.record(&pointer));
            let stale = record.is_none_or(|record| {
                record.value["last_edited_time"].as_u64()
                    .is_none_or(|time| context.time_ms.saturating_sub(time) > PARENT_TOUCH_INTERVAL_MS)
            });
            if content.contains(&pointer) || stale {
                touches.push(Operation::touch(pointer, &context.user_id, context.time_ms));
            }
        }
        Ok(touches)
    }
}

/// A pure last-edited refresh, as appended to close every transaction.
fn is_touch(op: &Operation) -> bool {
    op.command == "update" && op.path.is_empty() && op.args.as_object().is_some_and(|fields| {
        fields.len() == 3 && fields.contains_key("last_edited_time")
            && fields.contains_key("last_edited_by_id") && fields.contains_key("last_edited_by_table")
    })
}

fn reissue(op: &Operation, command: &str, args: Value) -> Operation {
    let mut inverse = Operation::new(op.pointer.clone(), &[], command, args);
    inverse.path = op.path.clone();
    if matches!(op.command.as_str(), "updateBlockPropertyValue" | "updateCollectionPropertySchema") {
        inverse.args = json!({ "primitiveOp": { "command": command, "args": inverse.args } });
        inverse.command = op.command.clone();
        inverse.block_property_value_expected_versions = op.block_property_value_expected_versions.clone();
        inverse.additional_updated_pointers = op.additional_updated_pointers.clone();
    }
    inverse
}

fn restore_list_position(op: &Operation, id: &Value, list: &[Value], index: usize) -> Operation {
    if let Some(previous) = index.checked_sub(1).and_then(|index| list.get(index)) {
        reissue(op, "listAfter", json!({ "id": id, "after": previous }))
    } else {
        reissue(op, "listBefore", json!({ "id": id }))
    }
}

fn invalid(op: &Operation) -> ModelError { ModelError::InvalidOperation(op.command.clone()) }

fn at_path<'a>(mut value: &'a Value, path: &[String]) -> &'a Value {
    for key in path {
        value = if value.is_array() {
            key.parse::<usize>().ok().and_then(|index| value.get(index)).unwrap_or(&Value::Null)
        } else { &value[key] };
    }
    value
}

fn at_path_mut<'a>(mut value: &'a mut Value, path: &[String]) -> Option<&'a mut Value> {
    for key in path {
        if value.is_array() {
            value = value.get_mut(key.parse::<usize>().ok()?)?;
        } else {
            if value.is_null() { *value = Value::Object(Map::new()); }
            value = value.as_object_mut()?.entry(key).or_insert(Value::Null);
        }
    }
    Some(value)
}

fn as_array_mut(value: &mut Value) -> Option<&mut Vec<Value>> {
    if value.is_null() { *value = Value::Array(Vec::new()); }
    value.as_array_mut()
}

fn patch_object(value: &mut Value, args: &Value) -> Option<()> {
    let changes = args.as_object()?;
    if value.is_null() { *value = Value::Object(Map::new()); }
    value.as_object_mut()?.extend(changes.clone());
    Some(())
}

fn load_text(record: &Record, args: &Value) -> Result<CrdtText> {
    let text = CrdtText::from_data(&record.value["crdt_data"])?;
    // Search labels of slices are assigned by the server and may be stale locally;
    // the text instance identifies the slice owner.
    if args["textInstanceId"].as_str().is_some_and(|id| !text.has_instance(id)) {
        return Err(ModelError::Crdt("operation targets a different text instance"));
    }
    Ok(text)
}

fn store_text(record: &mut Record, text: &CrdtText) {
    record.value["crdt_data"]["title"] = text.to_property();
    record.value["properties"]["title"] = json!(text.segments().iter().map(crate::Segment::to_wire).collect::<Vec<_>>());
}
