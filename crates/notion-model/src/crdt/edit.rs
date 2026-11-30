use super::*;

impl CrdtText {
    pub fn insert_text(&mut self, client: &ClientId, offset: usize, content: &str) -> Result<Value> {
        self.insert(client, offset, content, true)
    }

    pub(crate) fn insert_copy(&mut self, client: &ClientId, offset: usize, content: &str) -> Result<Value> {
        self.insert(client, offset, content, false)
    }

    fn insert(&mut self, client: &ClientId, offset: usize, content: &str, context: bool) -> Result<Value> {
        let origin = self.origin(offset)?;
        self.insert_at_origin(client, &origin, content, context)
    }

    pub(crate) fn insert_at_origin(&mut self, client: &ClientId, origin: &ItemRef, content: &str, context: bool) -> Result<Value> {
        if content.is_empty() {
            return Err(ModelError::InvalidRange);
        }
        let id = self.allocate(client, utf16_len(content))?;
        let mut args = json!({
            "type": "insertText", "textInstanceId": self.text_instance_id, "searchLabel": self.search_label,
            "id": id, "originId": origin, "content": content,
        });
        if context {
            args["prevItems"] = self.prev_items(origin)?;
        }
        self.apply_insert(&args)?;
        Ok(args)
    }

    pub fn delete_text(&mut self, range: Range<usize>) -> Result<Value> {
        self.check_range(&range)?;
        let mut byte = 0;
        let mut ranges = Vec::<(ItemId, u64)>::new();
        for run in self.runs() {
            let text = run.text();
            let end = byte + text.len();
            if byte < range.end && range.start < end && !text.is_empty() {
                let first = range.start.saturating_sub(byte);
                let last = range.end.min(end) - byte;
                let id = run.i.offset(utf16_len(&text[..first]));
                let len = utf16_len(&text[first..last]);
                if let Some((prev, count)) = ranges.last_mut()
                    && prev.0 == id.0 && prev.1 + *count == id.1
                {
                    *count += len;
                } else if len != 0 {
                    ranges.push((id, len));
                }
            }
            byte = end;
        }
        let args = self.delete_args(ranges);
        self.apply_delete(&args)?;
        Ok(args)
    }

    pub(crate) fn delete_args(&self, ranges: Vec<(ItemId, u64)>) -> Value {
        json!({
            "type": "deleteText", "textInstanceId": self.text_instance_id, "searchLabel": self.search_label,
            "idRanges": ranges,
        })
    }

    pub fn add_annotation(&mut self, client: &ClientId, range: Range<usize>, mark: &Mark) -> Result<Value> {
        self.check_range(&range)?;
        if range.is_empty() {
            return Err(ModelError::InvalidRange);
        }
        let start = self.before(range.start)?;
        let end = if mark.is_mention() {
            Anchor { id: self.origin(range.end)?, anchor: AnchorSide::After }
        } else {
            self.before(range.end)?
        };
        let id = self.allocate(client, 1)?;
        let args = self.annotation_args(&id, start, end, mark.to_wire());
        self.apply_annotation(&args)?;
        Ok(args)
    }

    fn annotation_args(&self, id: &ItemId, start: Anchor, end: Anchor, mark: Value) -> Value {
        json!({ "type": "addAnnotation", "textInstanceId": self.text_instance_id, "searchLabel": self.search_label,
            "id": id, "start": start, "end": end, "annotation": mark })
    }

    pub(super) fn allocate(&self, client: &ClientId, units: u64) -> Result<ItemId> {
        let next = self.next_counter(client);
        next.checked_add(units).ok_or(ModelError::Crdt("counter overflow"))?;
        Ok(ItemId(client.0.clone(), next))
    }

    pub(super) fn origin(&self, offset: usize) -> Result<ItemRef> {
        match self.visible_location(offset)? {
            Some((index, units)) => match &self.items[index] {
                Item::Text(run) => Ok(ItemRef::Item(run.i.offset(units - 1))),
                _ => unreachable!(),
            },
            None => Ok(ItemRef::START),
        }
    }

    pub(super) fn before(&self, offset: usize) -> Result<Anchor> {
        let mut byte = 0;
        for run in self.runs() {
            let text = run.text();
            if offset < byte + text.len() {
                let prefix = text.get(..offset - byte).ok_or(ModelError::InvalidRange)?;
                return Ok(Anchor { id: ItemRef::Item(run.i.offset(utf16_len(prefix))), anchor: AnchorSide::Before });
            }
            byte += text.len();
        }
        if byte == offset {
            Ok(Anchor { id: ItemRef::END, anchor: AnchorSide::Before })
        } else {
            Err(ModelError::InvalidRange)
        }
    }

    fn prev_items(&self, origin: &ItemRef) -> Result<Value> {
        let mut prev = Vec::new();
        let mut id = origin.clone();
        let mut seen = FxHashSet::default();
        // Context follows the origin chain, starting with the nearest predecessor.
        while seen.insert(id.clone()) {
            let (index, _) = self.find(&id)?;
            match &self.items[index] {
                Item::Start => {
                    prev.push(json!({"type": "start"}));
                    break;
                }
                Item::End => break,
                Item::Split { o, .. } => id = o.clone(),
                Item::Text(run) => {
                    let mut item = json!({ "type": "text", "originId": run.o, "id": run.i,
                        "length": run.units(), "deleted": run.l < 0 });
                    if run.l >= 0 {
                        item["content"] = json!(run.text());
                    }
                    if !run.b.is_empty() || !run.a.is_empty() {
                        for (key, markers) in [("annotationOpsBefore", &run.b), ("annotationOpsAfter", &run.a)] {
                            item[key] = json!(markers.iter().map(|a| {
                                self.annotation_args(&a.i, (&a.s).into(), (&a.e).into(), a.a.clone())
                            }).collect::<Vec<_>>());
                        }
                    }
                    prev.push(item);
                    id = run.o.clone();
                }
            }
        }
        Ok(json!(prev))
    }

    fn index_after(&mut self, origin: &ItemRef) -> Result<usize> {
        let (index, units) = self.find(origin)?;
        if matches!(self.items[index], Item::Text(_)) {
            self.split_run(index, units + 1)?;
        }
        Ok(index + 1)
    }

    pub(crate) fn apply_insert(&mut self, args: &Value) -> Result<()> {
        let id: ItemId = serde_json::from_value(args["id"].clone())?;
        let origin: ItemRef = serde_json::from_value(args["originId"].clone())?;
        let content = args["content"].as_str().ok_or(ModelError::Crdt("missing insert content"))?;
        let length = utf16_len(content);
        if length == 0 || id.1.checked_add(length).is_none() {
            return Err(ModelError::Crdt("invalid insert length"));
        }
        if let Ok((index, units)) = self.find(&ItemRef::Item(id.clone())) {
            if matches!(&self.items[index], Item::Text(run) if units + length <= run.units()) {
                return Ok(()); // Retry, including a run since tombstoned by undo.
            }
            return Err(ModelError::Crdt("overlapping insert identity"));
        }
        if self.runs().any(|run| run.i.0 == id.0 && run.i.1 > id.1 && run.i.1 < id.1 + length) {
            return Err(ModelError::Crdt("overlapping insert identity"));
        }
        let index = self.index_after(&origin)?;
        if index == self.items.len() {
            return Err(ModelError::Crdt("cannot insert after end"));
        }
        if let Item::Text(run) = &mut self.items[index - 1]
            && run.l > 0 && run.i.0 == id.0 && run.i.1 + run.units() == id.1 && run.a.is_empty()
        {
            run.l += length as i64;
            run.c.as_mut().expect("live run").push_str(content);
        } else {
            self.items.insert(index, Item::Text(Run { i: id, o: origin, l: length as i64,
                c: Some(content.into()), b: Vec::new(), a: Vec::new() }));
        }
        Ok(())
    }

    pub(crate) fn apply_delete(&mut self, args: &Value) -> Result<()> {
        let ranges: Vec<(ItemId, u64)> = serde_json::from_value(args["idRanges"].clone())?;
        // Validate all intersecting UTF-16 boundaries before mutating the text.
        for (id, len) in &ranges {
            let end = id.1.checked_add(*len).ok_or(ModelError::InvalidRange)?;
            for run in self.runs().filter(|run| run.l > 0 && run.i.0 == id.0) {
                let first = id.1.max(run.i.1);
                let last = end.min(run.i.1 + run.units());
                if first < last {
                    utf16_boundary(run.text(), first - run.i.1)?;
                    utf16_boundary(run.text(), last - run.i.1)?;
                }
            }
        }
        for (id, len) in ranges {
            let end = id.1 + len;
            let mut index = 1;
            while index < self.items.len() - 1 {
                if let Item::Text(run) = &self.items[index] && run.l > 0 && run.i.0 == id.0 {
                    let first = id.1.max(run.i.1);
                    let last = end.min(run.i.1 + run.units());
                    if first < last {
                        let length = last - first;
                        let prefix = first - run.i.1;
                        if prefix > 0 {
                            self.split_run(index, prefix)?;
                            index += 1;
                        }
                        self.split_run(index, length)?;
                        if let Item::Text(run) = &mut self.items[index] {
                            run.l = -run.l;
                            run.c = None;
                        }
                    }
                }
                index += 1;
            }
        }
        Ok(())
    }

    pub(crate) fn apply_annotation(&mut self, args: &Value) -> Result<()> {
        let id: ItemId = serde_json::from_value(args["id"].clone())?;
        if self.markers().any(|marker| marker.i == id) {
            return Ok(());
        }
        let start: Anchor = serde_json::from_value(args["start"].clone())?;
        let end: Anchor = serde_json::from_value(args["end"].clone())?;
        if self.anchor_offset(&start)? > self.anchor_offset(&end)? {
            return Err(ModelError::InvalidRange);
        }
        self.place_marker(Annotation { i: id, s: start.into(), e: end.into(), a: args["annotation"].clone() })
    }

    pub(super) fn place_marker(&mut self, marker: Annotation) -> Result<()> {
        let end = Anchor::from(&marker.e);
        let (index, unit) = self.find(&end.id)?;
        if let Item::Text(_) = &self.items[index] {
            self.split_run(index, unit + u64::from(end.anchor == AnchorSide::After))?;
        }

        let start = Anchor::from(&marker.s);
        let (mut index, unit) = self.find(&start.id)?;
        if !matches!(self.items.get(index), Some(Item::Text(_))) {
            if matches!(start.id, ItemRef::START) {
                index = self.items.iter().position(|item| matches!(item, Item::Text(_)))
                    .ok_or(ModelError::Crdt("annotation without text"))?;
            } else {
                return Err(ModelError::Crdt("unsupported annotation start"));
            }
        } else if start.anchor == AnchorSide::Before && unit > 0 {
            self.split_run(index, unit)?;
            index += 1;
        } else if start.anchor == AnchorSide::After {
            self.split_run(index, unit + 1)?;
        }
        if let Item::Text(run) = &mut self.items[index] {
            match start.anchor {
                AnchorSide::Before => run.b.push(marker),
                AnchorSide::After => run.a.push(marker),
            }
        }
        Ok(())
    }

    pub(crate) fn apply_remove_annotation(&mut self, args: &Value) -> Result<()> {
        let id: ItemId = serde_json::from_value(args["id"].clone())?;
        for item in &mut self.items {
            if let Item::Text(run) = item {
                run.b.retain(|marker| marker.i != id);
                run.a.retain(|marker| marker.i != id);
            }
        }
        Ok(())
    }

    pub(crate) fn annotation_for_undo(&self, args: &Value) -> Result<Option<Value>> {
        let id: ItemId = serde_json::from_value(args["id"].clone())?;
        Ok(self.markers().find(|marker| marker.i == id).map(|marker| {
            self.annotation_args(&marker.i, (&marker.s).into(), (&marker.e).into(), marker.a.clone())
        }))
    }

    pub(crate) fn restore_deleted(&self, after: &mut Self, client: &ClientId, args: &Value) -> Result<Vec<Value>> {
        let ranges: Vec<(ItemId, u64)> = serde_json::from_value(args["idRanges"].clone())?;
        let mut inserts = Vec::new();
        let mut byte = 0;
        for run in self.runs() {
            let text = run.text();
            for (id, len) in ranges.iter().filter(|(id, _)| id.0 == run.i.0 && !text.is_empty()) {
                let first = id.1.max(run.i.1);
                let last = (id.1 + len).min(run.i.1 + run.units());
                if first < last {
                    let start = utf16_boundary(text, first - run.i.1)?;
                    let end = utf16_boundary(text, last - run.i.1)?;
                    let origin = ItemRef::Item(run.i.offset(last - run.i.1 - 1));
                    inserts.push((byte + start..byte + end, &text[start..end], origin));
                }
            }
            byte += text.len();
        }
        let spans = self.spans();
        let mut ops = Vec::new();
        for (old_range, text, origin) in inserts {
            let byte = after.anchor_offset(&Anchor { id: origin.clone(), anchor: AnchorSide::After })?;
            ops.push(after.insert_at_origin(client, &origin, text, false)?);
            // Existing markers usually expand across a re-insertion. Restore only
            // marks whose surviving anchors no longer cover the restored text.
            let existing = after.spans();
            for span in &spans {
                let first = old_range.start.max(span.range.start);
                let last = old_range.end.min(span.range.end);
                if first < last {
                    let range = byte + first - old_range.start..byte + last - old_range.start;
                    if !existing.iter().any(|span_after| span_after.mark == span.mark
                        && span_after.range.start <= range.start && range.end <= span_after.range.end)
                    {
                        ops.push(after.add_annotation(client, range, &span.mark)?);
                    }
                }
            }
        }
        Ok(ops)
    }
}
