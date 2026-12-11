use super::*;

impl CrdtText {
    pub fn insert_text(
        &mut self,
        client: &ClientId,
        offset: usize,
        content: &str,
    ) -> Result<Value> {
        self.insert(client, offset, content, true)
    }

    pub(crate) fn insert_copy(
        &mut self,
        client: &ClientId,
        offset: usize,
        content: &str,
    ) -> Result<Value> {
        self.insert(client, offset, content, false)
    }

    fn insert(
        &mut self,
        client: &ClientId,
        offset: usize,
        content: &str,
        context: bool,
    ) -> Result<Value> {
        let (node, origin) = self.origin(offset)?;
        self.insert_at_origin(client, node, &origin, content, context)
    }

    /// Insert into slice `node` after `origin`; the operation carries that slice's identity.
    pub(crate) fn insert_at_origin(
        &mut self,
        client: &ClientId,
        node: usize,
        origin: &ItemRef,
        content: &str,
        context: bool,
    ) -> Result<Value> {
        if content.is_empty() {
            return Err(ModelError::InvalidRange);
        }
        let id = self.allocate(client, utf16_len(content))?;
        let (x, l) = self.identity(node);
        let mut args = json!({
            "type": "insertText", "textInstanceId": x, "searchLabel": l,
            "id": id, "originId": origin, "content": content,
        });
        if context {
            args["prevItems"] = self.prev_items(node, origin)?;
        }
        self.apply_insert(&args)?;
        Ok(args)
    }

    /// One deleteText per slice the range touches.
    pub fn delete_text(&mut self, range: Range<usize>) -> Result<Vec<Value>> {
        self.check_range(&range)?;
        let mut byte = 0;
        let mut groups: Vec<(usize, Vec<(ItemId, u64)>)> = Vec::new();
        for run in self.runs() {
            let text = run.text();
            let end = byte + text.len();
            if byte < range.end && range.start < end && !text.is_empty() {
                let first = range.start.saturating_sub(byte);
                let last = range.end.min(end) - byte;
                let id = run.i.offset(utf16_len(&text[..first]));
                let len = utf16_len(&text[first..last]);
                if len != 0 {
                    let position = groups.iter().position(|(node, _)| *node == run.n).unwrap_or_else(|| {
                        groups.push((run.n, Vec::new()));
                        groups.len() - 1
                    });
                    let ranges = &mut groups[position].1;
                    if let Some((prev, count)) = ranges.last_mut()
                        && prev.0 == id.0
                        && prev.1 + *count == id.1
                    {
                        *count += len;
                    } else {
                        ranges.push((id, len));
                    }
                }
            }
            byte = end;
        }
        let mut ops = Vec::new();
        for (node, ranges) in groups {
            let (x, l) = self.identity(node);
            let args = json!({ "type": "deleteText", "textInstanceId": x, "searchLabel": l, "idRanges": ranges });
            self.apply_delete(&args)?;
            ops.push(args);
        }
        Ok(ops)
    }

    /// A deleteText addressing the same slice as `args` (undo of an insert).
    pub(crate) fn delete_args_like(args: &Value, ranges: Vec<(ItemId, u64)>) -> Value {
        json!({
            "type": "deleteText", "textInstanceId": args["textInstanceId"], "searchLabel": args["searchLabel"],
            "idRanges": ranges,
        })
    }

    /// Visible pieces of `range`, one per contiguous slice.
    fn node_chunks(&self, range: &Range<usize>) -> Vec<(usize, Range<usize>)> {
        let mut chunks: Vec<(usize, Range<usize>)> = Vec::new();
        let mut byte = 0;
        for run in self.runs() {
            let len = run.text().len();
            let first = range.start.max(byte);
            let last = range.end.min(byte + len);
            if first < last {
                match chunks.last_mut() {
                    Some((node, chunk)) if *node == run.n && chunk.end == first => chunk.end = last,
                    _ => chunks.push((run.n, first..last)),
                }
            }
            byte += len;
        }
        chunks
    }

    /// Anchor before the visible character at `offset`.
    fn before_char(&self, offset: usize) -> Result<(usize, Anchor)> {
        let mut byte = 0;
        for run in self.runs() {
            let text = run.text();
            if offset < byte + text.len() {
                let prefix = text.get(..offset - byte).ok_or(ModelError::InvalidRange)?;
                return Ok((run.n, Anchor {
                    id: ItemRef::Item(run.i.offset(utf16_len(prefix))),
                    anchor: AnchorSide::Before,
                }));
            }
            byte += text.len();
        }
        Err(ModelError::InvalidRange)
    }

    /// End anchor of a chunk in slice `node` ending at `offset`: before the next
    /// character when it is in the same slice, else the slice's own boundary.
    fn chunk_end(&self, node: usize, offset: usize) -> Result<Anchor> {
        if let Ok((next, anchor)) = self.before_char(offset)
            && next == node
        {
            return Ok(anchor);
        }
        let last = match self.visible_location(offset)? {
            Some((index, _)) => index,
            None => 0,
        };
        for item in &self.items[last + 1..] {
            if item.node() != node {
                continue;
            }
            match item {
                Item::Text(run) if run.l > 0 => {
                    return Ok(Anchor { id: ItemRef::Item(run.i.clone()), anchor: AnchorSide::Before });
                }
                Item::Split { i, .. } => {
                    return Ok(Anchor { id: ItemRef::Item(i.clone()), anchor: AnchorSide::Before });
                }
                Item::End { .. } => break,
                _ => (),
            }
        }
        Ok(Anchor { id: ItemRef::END, anchor: AnchorSide::Before })
    }

    /// One addAnnotation per slice the range touches.
    pub fn add_annotation(
        &mut self,
        client: &ClientId,
        range: Range<usize>,
        mark: &Mark,
    ) -> Result<Vec<Value>> {
        self.check_range(&range)?;
        if range.is_empty() {
            return Err(ModelError::InvalidRange);
        }
        let mut ops = Vec::new();
        for (node, chunk) in self.node_chunks(&range) {
            let (_, start) = self.before_char(chunk.start)?;
            let end = if mark.is_mention() {
                let (_, origin) = self.origin(chunk.end)?;
                Anchor { id: origin, anchor: AnchorSide::After }
            } else {
                self.chunk_end(node, chunk.end)?
            };
            let id = self.allocate(client, 1)?;
            let args = self.annotation_args(node, &id, start, end, mark.to_wire());
            self.apply_annotation(&args)?;
            ops.push(args);
        }
        Ok(ops)
    }

    fn annotation_args(&self, node: usize, id: &ItemId, start: Anchor, end: Anchor, mark: Value) -> Value {
        let (x, l) = self.identity(node);
        json!({ "type": "addAnnotation", "textInstanceId": x, "searchLabel": l,
            "id": id, "start": start, "end": end, "annotation": mark })
    }

    fn remove_args(x: &Value, l: &Value, id: &ItemId, start: Anchor, end: Anchor, key: &str) -> Value {
        json!({ "type": "removeAnnotation", "textInstanceId": x, "searchLabel": l,
            "id": id, "start": start, "end": end, "annotationKey": key })
    }

    fn marker_args(&self, node: usize, marker: &Annotation) -> Value {
        match &marker.k {
            None => self.annotation_args(
                node,
                &marker.i,
                (&marker.s).into(),
                (&marker.e).into(),
                marker.a.clone(),
            ),
            Some(key) => {
                let (x, l) = self.identity(node);
                Self::remove_args(&json!(x), &json!(l), &marker.i, (&marker.s).into(), (&marker.e).into(), key)
            }
        }
    }

    /// Remove inline formatting over `range` (J1): a `removeAnnotation` with
    /// its own fresh marker id and only the annotation key, one per slice. Colour
    /// removal anchors at the start sentinel instead of the first item (J3, observed
    /// for a selection starting at offset 0).
    pub fn remove_annotation(
        &mut self,
        client: &ClientId,
        range: Range<usize>,
        mark: &Mark,
    ) -> Result<Vec<Value>> {
        self.check_range(&range)?;
        if range.is_empty() {
            return Err(ModelError::InvalidRange);
        }
        let key = annotation_key(mark).ok_or(ModelError::Unavailable("unsupported annotation"))?;
        let mut ops = Vec::new();
        for (node, chunk) in self.node_chunks(&range) {
            let start = if matches!(mark, Mark::Color(_)) && chunk.start == 0 && !self.is_nested() {
                Anchor {
                    id: ItemRef::START,
                    anchor: AnchorSide::After,
                }
            } else {
                self.before_char(chunk.start)?.1
            };
            let end = self.chunk_end(node, chunk.end)?;
            let id = self.allocate(client, 1)?;
            let (x, l) = self.identity(node);
            let args = Self::remove_args(&json!(x), &json!(l), &id, start, end, &key);
            self.apply_remove_annotation(&args)?;
            ops.push(args);
        }
        Ok(ops)
    }

    pub(super) fn allocate(&self, client: &ClientId, units: u64) -> Result<ItemId> {
        // Never hand out a counter this session spent before in this text, even if the
        // local copy lost that change (e.g. replaced by an older server copy).
        let next = self.next_counter(client).max(client.spent(&self.text_instance_id));
        let end = next.checked_add(units)
            .ok_or(ModelError::Crdt("counter overflow"))?;
        client.spend(&self.text_instance_id, end);
        Ok(ItemId(client.0.clone(), next))
    }

    /// Where typing at `offset` attaches: the visible character to the left (in its
    /// slice), or at the very beginning the nearest slice start to the left of the first
    /// character (a start sentinel or a leading split).
    pub(super) fn origin(&self, offset: usize) -> Result<(usize, ItemRef)> {
        if let Some((index, units)) = self.visible_location(offset)?
            && let Item::Text(run) = &self.items[index]
        {
            return Ok((run.n, ItemRef::Item(run.i.offset(units - 1))));
        }
        let slot = self.items.iter()
            .position(|item| matches!(item, Item::Text(run) if run.l > 0))
            .unwrap_or(self.items.len());
        for index in (0..slot).rev() {
            match &self.items[index] {
                Item::Start { n, .. } => return Ok((*n, ItemRef::START)),
                Item::Split { i, n, .. } if self.is_leading(index) => return Ok((*n, ItemRef::Item(i.clone()))),
                _ => (),
            }
        }
        Ok((0, ItemRef::START))
    }

    /// Context for an insert: the origin chain within the insertion slice, nearest first.
    /// It ends at the start sentinel, at the slice's leading split, or where the chain
    /// leaves the slice.
    fn prev_items(&self, node: usize, origin: &ItemRef) -> Result<Value> {
        let x = self.nodes[node].x.clone();
        let mut prev: Vec<Value> = Vec::new();
        let mut id = origin.clone();
        let mut seen = FxHashSet::default();
        while seen.insert(id.clone()) {
            let (index, _) = match self.find(&x, &id) {
                Ok(found) => found,
                Err(_) if self.is_nested() => break,
                Err(err) => return Err(err),
            };
            if self.items[index].node() != node {
                break;
            }
            match &self.items[index] {
                Item::Start { .. } => {
                    prev.push(json!({"type": "start"}));
                    break;
                }
                Item::End { .. } => break,
                Item::Split { i, o, b, a, .. } if self.is_leading(index) => {
                    let mut item = json!({"type":"split", "originId":o, "id":i});
                    for (key, markers) in [("annotationOpsBefore", b), ("annotationOpsAfter", a)] {
                        if !markers.is_empty() { item[key] = json!(markers.iter().map(|m| self.marker_args(node, m)).collect::<Vec<_>>()); }
                    }
                    prev.push(item);
                    break;
                }
                Item::Split { o, .. } => id = o.clone(),
                Item::Text(run) => {
                    let mut item = json!({ "type": "text", "originId": run.o, "id": run.i,
                        "length": run.units(), "deleted": run.l < 0 });
                    if run.l >= 0 {
                        item["content"] = json!(run.text());
                    }
                    if !run.b.is_empty() || !run.a.is_empty() {
                        for (key, markers) in [
                            ("annotationOpsBefore", &run.b),
                            ("annotationOpsAfter", &run.a),
                        ] {
                            if !markers.is_empty() { item[key] = json!(
                                markers
                                    .iter()
                                    .map(|marker| self.marker_args(node, marker))
                                    .collect::<Vec<_>>()
                            ); }
                        }
                    }
                    let merge = prev.last().is_some_and(|next| {
                        next["type"] == "text"
                            && next["deleted"] == item["deleted"]
                            && next["id"][0] == item["id"][0]
                            && next["id"][1].as_u64() == Some(run.i.1 + run.units())
                            && next.get("annotationOpsBefore").is_none()
                            && next.get("annotationOpsAfter").is_none()
                            && item.get("annotationOpsBefore").is_none()
                            && item.get("annotationOpsAfter").is_none()
                    });
                    if merge {
                        let next = prev.last_mut().expect("merge has previous item");
                        let length = next["length"].as_u64().unwrap_or(0) + run.units();
                        if run.l >= 0 {
                            next["content"] = json!(format!(
                                "{}{}",
                                run.text(),
                                next["content"].as_str().unwrap_or("")
                            ));
                        }
                        next["length"] = json!(length);
                        next["id"] = json!(run.i);
                        next["originId"] = json!(run.o);
                    } else {
                        prev.push(item);
                    }
                    id = run.o.clone();
                }
            }
        }
        Ok(json!(prev))
    }

    /// Index right after `origin` (splitting its run) and the origin's slice.
    fn index_after(&mut self, x: &str, origin: &ItemRef) -> Result<(usize, usize)> {
        let (index, units) = self.find(x, origin)?;
        if matches!(self.items[index], Item::End { .. }) {
            return Err(ModelError::Crdt("cannot insert after end"));
        }
        if matches!(self.items[index], Item::Text(_)) {
            self.split_run(index, units + 1)?;
        }
        Ok((index + 1, self.items[index].node()))
    }

    pub(super) fn scope(&self, args: &Value) -> String {
        args["textInstanceId"].as_str().unwrap_or(&self.text_instance_id).to_owned()
    }

    pub(crate) fn apply_insert(&mut self, args: &Value) -> Result<()> {
        let x = self.scope(args);
        let id: ItemId = serde_json::from_value(args["id"].clone())?;
        let origin: ItemRef = serde_json::from_value(args["originId"].clone())?;
        let content = args["content"]
            .as_str()
            .ok_or(ModelError::Crdt("missing insert content"))?;
        let length = utf16_len(content);
        if length == 0 || id.1.checked_add(length).is_none() {
            return Err(ModelError::Crdt("invalid insert length"));
        }
        if let Ok((index, units)) = self.find(&x, &ItemRef::Item(id.clone())) {
            if matches!(&self.items[index], Item::Text(run) if units + length <= run.units()) {
                return Ok(()); // Retry, including a run since tombstoned by undo.
            }
            return Err(ModelError::Crdt("overlapping insert identity"));
        }
        if self
            .runs()
            .any(|run| self.nodes[run.n].x == x && run.i.0 == id.0 && run.i.1 > id.1 && run.i.1 < id.1 + length)
        {
            return Err(ModelError::Crdt("overlapping insert identity"));
        }
        let (index, node) = self.index_after(&x, &origin)?;
        if let Item::Text(run) = &mut self.items[index - 1]
            && run.l > 0
            && run.n == node
            && run.i.0 == id.0
            && run.i.1 + run.units() == id.1
            && run.a.is_empty()
        {
            run.l += length as i64;
            run.c.as_mut().expect("live run").push_str(content);
        } else {
            self.items.insert(
                index,
                Item::Text(Run {
                    i: id,
                    o: origin,
                    l: length as i64,
                    c: Some(content.into()),
                    b: Vec::new(),
                    a: Vec::new(),
                    n: node,
                }),
            );
        }
        Ok(())
    }

    pub(crate) fn apply_delete(&mut self, args: &Value) -> Result<()> {
        let x = self.scope(args);
        let ranges: Vec<(ItemId, u64)> = serde_json::from_value(args["idRanges"].clone())?;
        // Validate all intersecting UTF-16 boundaries before mutating the text.
        for (id, len) in &ranges {
            let end = id.1.checked_add(*len).ok_or(ModelError::InvalidRange)?;
            for run in self.runs().filter(|run| run.l > 0 && run.i.0 == id.0 && self.nodes[run.n].x == x) {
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
            let mut index = 0;
            while index < self.items.len() {
                if let Item::Text(run) = &self.items[index]
                    && run.l > 0
                    && run.i.0 == id.0
                    && self.nodes[run.n].x == x
                {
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
        let x = self.scope(args);
        let id: ItemId = serde_json::from_value(args["id"].clone())?;
        if self.markers().any(|(node, marker)| marker.i == id && self.nodes[node].x == x) {
            return Ok(());
        }
        let start: Anchor = serde_json::from_value(args["start"].clone())?;
        let end: Anchor = serde_json::from_value(args["end"].clone())?;
        if self.anchor_offset(&x, &start)? > self.anchor_offset(&x, &end)? {
            return Err(ModelError::InvalidRange);
        }
        self.place_marker(&x, Annotation {
            i: id,
            s: start.into(),
            e: end.into(),
            a: args["annotation"].clone(),
            k: None,
        })
    }

    pub(super) fn place_marker(&mut self, x: &str, marker: Annotation) -> Result<()> {
        let end = Anchor::from(&marker.e);
        let (index, unit) = self.find(x, &end.id)?;
        if let Item::Text(_) = &self.items[index] {
            self.split_run(index, unit + u64::from(end.anchor == AnchorSide::After))?;
        }

        let start = Anchor::from(&marker.s);
        let (mut index, unit) = self.find(x, &start.id)?;
        if !matches!(self.items.get(index), Some(Item::Text(_))) {
            // A start-boundary anchor is stored on the start sentinel itself,
            // like the colour remove in J3.
            if start.id == ItemRef::START
                && let Some(Item::Start { b, a, .. }) = self.items.get_mut(index)
            {
                match start.anchor {
                    AnchorSide::Before => b.push(marker),
                    AnchorSide::After => a.push(marker),
                }
                return Ok(());
            }
            return Err(ModelError::Crdt("unsupported annotation start"));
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

    /// The CRDT is append-only: the add stays and a remove marker is placed
    /// at its anchors (J1). The remove covers adds of a matching key that are
    /// not later than itself; readers merge both kinds of markers.
    pub(crate) fn apply_remove_annotation(&mut self, args: &Value) -> Result<()> {
        let x = self.scope(args);
        let id: ItemId = serde_json::from_value(args["id"].clone())?;
        if self.markers().any(|(node, marker)| marker.i == id && self.nodes[node].x == x) {
            return Ok(());
        }
        let start: Anchor = serde_json::from_value(args["start"].clone())?;
        let end: Anchor = serde_json::from_value(args["end"].clone())?;
        let key = args["annotationKey"]
            .as_str()
            .ok_or(ModelError::Crdt("missing annotationKey"))?;
        if self.anchor_offset(&x, &start)? > self.anchor_offset(&x, &end)? {
            return Err(ModelError::InvalidRange);
        }
        self.place_marker(&x, Annotation {
            i: id,
            s: start.into(),
            e: end.into(),
            a: Value::Null,
            k: Some(key.into()),
        })
    }

    /// Captured-shape undo of an `addAnnotation` (J4): a `removeAnnotation`
    /// with a fresh marker id over the same anchors, keyed by the added mark.
    pub(crate) fn remove_annotation_args(
        &self,
        client: &ClientId,
        add_args: &Value,
    ) -> Result<Value> {
        let start: Anchor = serde_json::from_value(add_args["start"].clone())?;
        let end: Anchor = serde_json::from_value(add_args["end"].clone())?;
        let key = annotation_key(&Mark::from_wire(&add_args["annotation"]))
            .ok_or(ModelError::Crdt("missing addAnnotation annotation"))?;
        let id = self.allocate(client, 1)?;
        Ok(Self::remove_args(&add_args["textInstanceId"], &add_args["searchLabel"], &id, start, end, &key))
    }

    /// Captured-shape undo of a `removeAnnotation` (J4): an `addAnnotation`
    /// with a fresh marker id restoring the latest matching annotation. The
    /// value comes from the add markers still stored in the CRDT.
    pub(crate) fn add_annotation_args_for_remove(
        &self,
        _client: &ClientId,
        remove_args: &Value,
    ) -> Result<Value> {
        let x = self.scope(remove_args);
        let start: Anchor = serde_json::from_value(remove_args["start"].clone())?;
        let end: Anchor = serde_json::from_value(remove_args["end"].clone())?;
        let key = remove_args["annotationKey"]
            .as_str()
            .ok_or(ModelError::Crdt("missing annotationKey"))?;
        let span = self.anchor_offset(&x, &start)?..self.anchor_offset(&x, &end)?;
        let annotation = self
            .markers()
            .filter(|(node, marker)| self.nodes[*node].x == x && marker.k.is_none() && key_matches(key, &marker.a))
            .filter_map(|(node, marker)| Some((marker, self.span_of(node, marker)?.range)))
            .filter(|(_, range)| range.start < span.end && span.start < range.end)
            .max_by(|(left, _), (right, _)| marker_order(left, right))
            .map(|(marker, _)| marker.a.clone())
            .unwrap_or(json!([key]));
        // The redo continues the remove marker's client with a higher counter, so
        // it is ordered after the remove (J4: r21 then a22) and cannot collide
        // with an id already spent by that client.
        let remove_id: ItemId = serde_json::from_value(remove_args["id"].clone())?;
        let client = ClientId::from(remove_id.0.clone());
        let counter = remove_id
            .1
            .saturating_add(1)
            .max(self.next_counter(&client));
        Ok(json!({ "type": "addAnnotation", "textInstanceId": remove_args["textInstanceId"],
            "searchLabel": remove_args["searchLabel"], "id": ItemId(remove_id.0, counter),
            "start": start, "end": end, "annotation": annotation }))
    }

    pub(crate) fn restore_deleted(
        &self,
        after: &mut Self,
        client: &ClientId,
        args: &Value,
    ) -> Result<Vec<Value>> {
        let x = self.scope(args);
        let ranges: Vec<(ItemId, u64)> = serde_json::from_value(args["idRanges"].clone())?;
        let mut inserts = Vec::new();
        let mut byte = 0;
        for run in self.runs() {
            let text = run.text();
            if self.nodes[run.n].x == x {
                for (id, len) in ranges
                    .iter()
                    .filter(|(id, _)| id.0 == run.i.0 && !text.is_empty())
                {
                    let first = id.1.max(run.i.1);
                    let last = (id.1 + len).min(run.i.1 + run.units());
                    if first < last {
                        let start = utf16_boundary(text, first - run.i.1)?;
                        let end = utf16_boundary(text, last - run.i.1)?;
                        let origin = ItemRef::Item(run.i.offset(last - run.i.1 - 1));
                        inserts.push((byte + start..byte + end, &text[start..end], origin, run.n));
                    }
                }
            }
            byte += text.len();
        }
        let spans = self.spans();
        let mut ops = Vec::new();
        for (old_range, text, origin, node) in inserts {
            let byte = after.anchor_offset(&x, &Anchor {
                id: origin.clone(),
                anchor: AnchorSide::After,
            })?;
            ops.push(after.insert_at_origin(client, node, &origin, text, false)?);
            // Existing markers usually expand across a re-insertion. Restore only
            // marks whose surviving anchors no longer cover the restored text.
            let existing = after.spans();
            for span in &spans {
                let first = old_range.start.max(span.range.start);
                let last = old_range.end.min(span.range.end);
                if first < last {
                    let range = byte + first - old_range.start..byte + last - old_range.start;
                    if !existing.iter().any(|span_after| {
                        span_after.mark == span.mark
                            && span_after.range.start <= range.start
                            && range.end <= span_after.range.end
                    }) {
                        ops.extend(after.add_annotation(client, range, &span.mark)?);
                    }
                }
            }
        }
        Ok(ops)
    }
}
