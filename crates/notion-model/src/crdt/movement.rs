use super::*;

impl CrdtText {
    /// Mark a suffix with an address usable by a subsequent slice move.
    pub fn split_text(&mut self, client: &ClientId, offset: usize) -> Result<Value> {
        self.require_structural_editable()?;
        let id = self.allocate(client, 1)?;
        let args = json!({
            "textInstanceId": self.text_instance_id, "searchLabel": self.search_label,
            "id": id, "originId": self.origin(offset)?,
        });
        self.apply_split(&args)?;
        Ok(args)
    }

    pub fn move_text_slice_into_block(
        &mut self, start: &ItemId, target_block_id: &str, target: &mut Self,
    ) -> Result<Value> {
        let args = self.move_args(start, target_block_id);
        self.apply_move(start, target, &ItemRef::END)?;
        Ok(args)
    }

    pub fn move_text_slice(
        &mut self, start: &ItemId, target_block_id: &str, target: &mut Self,
    ) -> Result<Value> {
        let end = target.merge_end();
        self.move_to_boundary(start, target_block_id, target, &end)
    }

    pub(crate) fn move_to_boundary(
        &mut self, start: &ItemId, target_block_id: &str, target: &mut Self, end: &ItemRef,
    ) -> Result<Value> {
        let mut args = self.move_args(start, target_block_id);
        args["targetTextInstanceId"] = json!(target.text_instance_id);
        args["targetSearchLabel"] = json!(target.search_label);
        args["targetTextSliceEndItemId"] = json!(end);
        args["isMerge"] = json!(true);
        self.apply_move(start, target, end)?;
        Ok(args)
    }

    fn move_args(&self, start: &ItemId, target_block_id: &str) -> Value {
        json!({
            "textInstanceId": self.text_instance_id, "textSliceStartItemId": start,
            "sourceSearchLabel": self.search_label, "targetBlockId": target_block_id,
        })
    }

    fn merge_end(&self) -> ItemRef {
        for item in self.items.iter().rev() {
            match item {
                Item::Split { i, .. } => return ItemRef::Item(i.clone()),
                Item::Text(run) if run.l > 0 => break,
                _ => (),
            }
        }
        ItemRef::END
    }

    pub(crate) fn apply_split(&mut self, args: &Value) -> Result<()> {
        let id: ItemId = serde_json::from_value(args["id"].clone())?;
        let origin: ItemRef = serde_json::from_value(args["originId"].clone())?;
        if let Ok((index, _)) = self.find(&ItemRef::Item(id.clone())) {
            return if matches!(self.items[index], Item::Split { .. }) {
                Ok(())
            } else {
                Err(ModelError::Crdt("overlapping split identity"))
            };
        }
        let index = self.index_after_for_split(&origin)?;
        self.items.insert(index, Item::Split { i: id, o: origin, b: Vec::new(), a: Vec::new() });
        Ok(())
    }

    fn index_after_for_split(&mut self, origin: &ItemRef) -> Result<usize> {
        let (index, unit) = self.find(origin)?;
        if matches!(self.items[index], Item::End { .. }) {
            return Err(ModelError::Crdt("cannot split after end"));
        }
        self.split_run(index, unit + 1)?;
        Ok(index + 1)
    }

    pub(crate) fn slice_offset(&self, id: &ItemRef) -> Result<usize> {
        self.anchor_offset(&Anchor { id: id.clone(), anchor: AnchorSide::Before })
    }

    pub(crate) fn apply_move(&mut self, start: &ItemId, target: &mut Self, end: &ItemRef) -> Result<()> {
        self.require_structural_editable()?;
        target.require_structural_editable()?;
        let start_ref = ItemRef::Item(start.clone());
        let (start_index, _) = self.find(&start_ref)?;
        let (target_index, _) = target.find(end)?;
        if !matches!(self.items[start_index], Item::Split { .. })
            || !matches!(target.items[target_index], Item::Split { .. } | Item::End { .. })
        {
            return Err(ModelError::Crdt("move requires a slice boundary"));
        }
        let source_byte = self.slice_offset(&start_ref)?;
        let target_byte = target.slice_offset(end)?;
        let source_markers: Vec<_> = self.markers().filter_map(|marker| {
            Some((marker.clone(), self.span_of(marker)?.range))
        }).filter(|(_, range)| range.end > source_byte).collect();
        let mut target_end_markers = Vec::new();
        if matches!(*end, ItemRef::END) {
            target_end_markers.extend(target.markers().filter(|m| matches!(m.e.i, ItemRef::END))
                .filter_map(|m| Some((m.i.clone(), target.span_of(m)?.range.end))));
        }

        let old_end = self.items.len() - 1;
        let mut moved: Vec<_> = self.items.drain(start_index + 1..old_end).collect();
        if moved.is_empty() {
            return Ok(());
        }
        // Independent instances may use the same session counter. Such a slice
        // needs scoped IDs; the action builder re-inserts it when scopes collide.
        // A previously moved split boundary can already exist in the target.
        // It is zero-width and redundant there; retain the target's boundary.
        if moved.iter().any(|item| match item {
            Item::Text(run) => target.runs().any(|other| other.i.0 == run.i.0
                && run.i.1 < other.i.1 + other.units() && other.i.1 < run.i.1 + run.units())
                || target.items.iter().any(|item| matches!(item, Item::Split { i, .. } if run.contains(i))),
            Item::Split { i, .. } => matches!(target.find(&ItemRef::Item(i.clone())), Ok((index, _))
                if !matches!(&target.items[index], Item::Split { .. })),
            _ => false,
        }) {
            self.items.splice(start_index + 1..start_index + 1, moved);
            return Err(ModelError::Crdt("overlapping slice identities"));
        }
        moved.retain(|item| !matches!(item, Item::Split { i, .. }
            if matches!(target.find(&ItemRef::Item(i.clone())), Ok((index, _))
                if matches!(&target.items[index], Item::Split { .. }))));

        // Redirect origins outside the moved suffix to the insertion boundary.
        let mut preceding = match target.items.get(target_index.wrapping_sub(1)) {
            Some(Item::Text(run)) => ItemRef::Item(run.i.offset(run.units() - 1)),
            Some(Item::Split { i, .. }) => ItemRef::Item(i.clone()),
            _ => ItemRef::START,
        };
        let mut known = Vec::<(ItemId, u64)>::new();
        for item in &mut moved {
            let (id, len, origin) = match item {
                Item::Text(run) => (run.i.clone(), run.units(), &mut run.o),
                Item::Split { i, o, .. } => (i.clone(), 1, o),
                _ => continue,
            };
            let origin_is_available = match origin {
                ItemRef::Item(id) => known.iter().any(|(first, len)| {
                    id.0 == first.0 && id.1 >= first.1 && id.1 - first.1 < *len
                }) || target.find(origin).is_ok(),
                ItemRef::Boundary(_) => false,
            };
            if !origin_is_available {
                *origin = preceding;
            }
            known.push((id.clone(), len));
            preceding = ItemRef::Item(id.offset(len - 1));
        }
        target.items.splice(target_index..target_index, moved);

        for (marker, range) in source_markers {
            self.remove_marker(&marker.i);
            target.remove_marker(&marker.i);
            if range.start < source_byte {
                let mut clipped = marker.clone();
                clipped.e = Anchor { id: start_ref.clone(), anchor: AnchorSide::Before }.into();
                self.place_marker(clipped)?;
            }
            let range = target_byte + range.start.saturating_sub(source_byte)..target_byte + range.end - source_byte;
            let start = target.before(range.start)?;
            let end = if Mark::from_wire(&marker.a).is_mention() {
                Anchor { id: target.origin(range.end)?, anchor: AnchorSide::After }
            } else {
                target.before(range.end)?
            };
            target.place_marker(Annotation { s: start.into(), e: end.into(), ..marker })?;
        }
        for (id, byte) in target_end_markers {
            let anchor = target.before(byte)?;
            for item in &mut target.items {
                if let Item::Text(run) = item {
                    for marker in run.b.iter_mut().chain(&mut run.a).filter(|marker| marker.i == id) {
                        marker.e = anchor.clone().into();
                    }
                }
            }
        }
        Ok(())
    }

    fn remove_marker(&mut self, id: &ItemId) {
        for item in &mut self.items {
            match item {
                Item::Text(run) => {
                    run.b.retain(|marker| &marker.i != id);
                    run.a.retain(|marker| &marker.i != id);
                }
                Item::Start { b, a } | Item::End { b, a } | Item::Split { b, a, .. } => {
                    b.retain(|marker| &marker.i != id);
                    a.retain(|marker| &marker.i != id);
                }
            }
        }
    }

}
