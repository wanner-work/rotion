//! Slice moves between blocks (Enter split, Backspace merge), live-captured
//! (fixtures SUMMARY4 and capture K):
//! - Enter inside a slice: `splitText` in the caret's slice (origin = character to the
//!   left), then `moveTextSliceIntoBlock` of that slice from the new split.
//! - Enter exactly where a slice begins: no split; the existing slice is moved.
//! - Merge: `splitText` at the start of the source's root slice, then `moveTextSlice`
//!   to the slice holding the end of the target's text, ending at its trailing split
//!   or at `"end"`.

use rustc_hash::FxHashMap;

use super::*;

/// Items cut out of a block together with their slices.
struct Fragment {
    items: Vec<Item>,
    nodes: Vec<Node>,
}

impl CrdtText {
    /// Mark a slice boundary at `offset`, in the slice of the character to the left.
    pub fn split_text(&mut self, client: &ClientId, offset: usize) -> Result<Value> {
        let (node, origin) = self.origin(offset)?;
        let id = self.allocate(client, 1)?;
        let (x, l) = self.identity(node);
        let args = json!({
            "textInstanceId": x, "searchLabel": l,
            "id": id, "originId": origin,
        });
        self.apply_split(&args)?;
        Ok(args)
    }

    /// Enter at `offset`: the optional `splitText` and the `moveTextSliceIntoBlock`
    /// that carries everything after the caret into `target`.
    pub fn enter_split(
        &mut self, client: &ClientId, offset: usize, target_block_id: &str, target: &mut Self,
    ) -> Result<(Option<Value>, Value)> {
        if let Some(index) = self.boundary_at(offset)
            && let Item::Split { i, n, .. } = &self.items[index]
        {
            let (start, node) = (i.clone(), *n);
            let moved = self.move_into_block(node, &start, target_block_id, target)?;
            return Ok((None, moved));
        }
        let split = self.split_text(client, offset)?;
        let start: ItemId = serde_json::from_value(split["id"].clone())?;
        let x = self.scope(&split);
        let (index, _) = self.find(&x, &ItemRef::Item(start.clone()))?;
        let node = self.items[index].node();
        let moved = self.move_into_block(node, &start, target_block_id, target)?;
        Ok((Some(split), moved))
    }

    /// A leading split right after the caret (only boundaries or tombstones between):
    /// Enter there moves that existing slice instead of splitting.
    fn boundary_at(&self, offset: usize) -> Option<usize> {
        let from = match self.visible_location(offset).ok()? {
            Some((index, units)) => match &self.items[index] {
                Item::Text(run) if units < run.units() => return None,
                _ => index + 1,
            },
            None => 0,
        };
        for index in from..self.items.len() {
            match &self.items[index] {
                Item::Text(run) if run.l > 0 => return None,
                Item::Split { .. } if self.is_leading(index) => return Some(index),
                _ => (),
            }
        }
        None
    }

    fn move_into_block(
        &mut self, node: usize, start: &ItemId, target_block_id: &str, target: &mut Self,
    ) -> Result<Value> {
        let (x, l) = self.identity(node);
        let args = json!({
            "textInstanceId": x, "textSliceStartItemId": start,
            "sourceSearchLabel": l, "targetBlockId": target_block_id,
        });
        self.apply_move_into(&x, start, target)?;
        Ok(args)
    }

    /// Backspace merge of this block into `target` (captured shape, see module docs).
    pub fn merge_into(
        &mut self, client: &ClientId, target_block_id: &str, target: &mut Self,
    ) -> Result<(Value, Value)> {
        let id = self.allocate(client, 1)?;
        let (x, l) = self.identity(0);
        let split = json!({
            "textInstanceId": x, "searchLabel": l, "id": id, "originId": "start",
        });
        self.apply_split(&split)?;
        let (node, end) = target.merge_end();
        let (tx, tl) = target.identity(node);
        let args = json!({
            "textInstanceId": x, "textSliceStartItemId": id, "sourceSearchLabel": l,
            "targetBlockId": target_block_id, "targetTextInstanceId": tx,
            "targetSearchLabel": tl, "targetTextSliceEndItemId": end, "isMerge": true,
        });
        self.apply_merge(&x, &id, target, &tx, &end)?;
        Ok((split, args))
    }

    /// The slice holding the end of the visible text and its closing item.
    fn merge_end(&self) -> (usize, ItemRef) {
        for index in (0..self.items.len()).rev() {
            match &self.items[index] {
                Item::End { .. } => continue,
                Item::Split { .. } if !self.is_leading(index) => continue,
                item => {
                    let node = item.node();
                    let last = self.items.iter().rposition(|item| item.node() == node).unwrap_or(index);
                    return (node, match &self.items[last] {
                        Item::Split { i, .. } => ItemRef::Item(i.clone()),
                        _ => ItemRef::END,
                    });
                }
            }
        }
        (0, ItemRef::END)
    }

    pub(crate) fn apply_split(&mut self, args: &Value) -> Result<()> {
        let x = self.scope(args);
        let id: ItemId = serde_json::from_value(args["id"].clone())?;
        let origin: ItemRef = serde_json::from_value(args["originId"].clone())?;
        if let Ok((index, _)) = self.find(&x, &ItemRef::Item(id.clone())) {
            return if matches!(self.items[index], Item::Split { .. }) {
                Ok(())
            } else {
                Err(ModelError::Crdt("overlapping split identity"))
            };
        }
        let (index, unit) = self.find(&x, &origin)?;
        if matches!(self.items[index], Item::End { .. }) {
            return Err(ModelError::Crdt("cannot split after end"));
        }
        let node = self.items[index].node();
        self.split_run(index, unit + 1)?;
        self.items.insert(index + 1, Item::Split { i: id, o: origin, b: Vec::new(), a: Vec::new(), n: node });
        Ok(())
    }

    /// Local effect of `moveTextSliceIntoBlock`: the slice from `start` (and everything
    /// after it that is not closing an enclosing slice) becomes a child of the target's root.
    pub(crate) fn apply_move_into(&mut self, x: &str, start: &ItemId, target: &mut Self) -> Result<()> {
        let (index, _) = self.find(x, &ItemRef::Item(start.clone()))?;
        if !matches!(self.items[index], Item::Split { .. }) {
            return Err(ModelError::Crdt("move requires a slice boundary"));
        }
        let fresh = !self.is_leading(index);
        let fragment = self.extract(index, fresh)?;
        let at = target.items.iter()
            .rposition(|item| item.node() == 0 && matches!(item, Item::End { .. }))
            .unwrap_or(target.items.len());
        target.graft(fragment, at, 0);
        Ok(())
    }

    /// Local effect of a merging `moveTextSlice`: everything from `start` moves behind
    /// the target slice's closing item `end`.
    pub(crate) fn apply_merge(
        &mut self, x: &str, start: &ItemId, target: &mut Self, target_x: &str, end: &ItemRef,
    ) -> Result<()> {
        let (index, _) = self.find(x, &ItemRef::Item(start.clone()))?;
        if !matches!(self.items[index], Item::Split { .. }) {
            return Err(ModelError::Crdt("move requires a slice boundary"));
        }
        let (target_index, _) = target.find(target_x, end)?;
        let (at, parent) = match &target.items[target_index] {
            Item::End { n, .. } => (target_index, *n),
            Item::Split { n, .. } => (target_index + 1, *n),
            _ => return Err(ModelError::Crdt("move requires a slice boundary")),
        };
        let fresh = !self.is_leading(index);
        let fragment = self.extract(index, fresh)?;
        target.graft(fragment, at, parent);
        Ok(())
    }

    /// Cut the slice starting at split `index` and everything after it, except the
    /// closing items of slices that began earlier. A fresh split stays behind as the
    /// source's trailing boundary, and formatting crossing it is carried on the moved
    /// split's `b` list, as the server stores it (SUMMARY4 §8).
    fn extract(&mut self, index: usize, fresh: bool) -> Result<Fragment> {
        let split_node = self.items[index].node();
        let x = self.nodes[split_node].x.clone();
        let boundary = self.byte_at(index);
        let crossing: Vec<Annotation> = if fresh {
            self.items[..index].iter()
                .filter(|item| self.nodes[item.node()].x == x)
                .flat_map(|item| {
                    let node = item.node();
                    let (before, after) = item.marker_lists();
                    before.iter().chain(after).map(move |marker| (node, marker))
                })
                .filter(|(node, marker)| self.span_of(*node, marker).is_some_and(|span| span.range.end > boundary))
                .map(|(_, marker)| marker.clone())
                .collect()
        } else {
            Vec::new()
        };
        let mut open: FxHashSet<usize> = self.items[..index].iter().map(Item::node).collect();
        if fresh {
            open.remove(&split_node);
        }
        let tail: Vec<Item> = self.items.drain(index..).collect();
        let (kept, mut moved): (Vec<Item>, Vec<Item>) = tail.into_iter().partition(|item| open.contains(&item.node()));
        if fresh {
            let mut marker = moved[0].clone();
            if let Item::Split { b, a, .. } = &mut marker {
                b.clear();
                a.clear();
            }
            self.items.push(marker);
        }
        self.items.extend(kept);
        if let Some(Item::Split { b, .. }) = moved.first_mut() {
            for marker in crossing {
                if !b.iter().any(|existing| existing.i == marker.i) {
                    b.push(marker);
                }
            }
        }

        // Slices of the fragment, in reading order.
        let mut map: FxHashMap<usize, usize> = FxHashMap::default();
        let mut nodes: Vec<Node> = Vec::new();
        for item in &moved {
            let old = item.node();
            if map.contains_key(&old) {
                continue;
            }
            map.insert(old, nodes.len());
            let mut node = self.nodes[old].clone();
            if fresh && old == split_node {
                let close = match moved.iter().rev().find(|item| item.node() == old) {
                    Some(Item::Split { i, .. }) => serde_json::to_string(i).expect("item id"),
                    _ => "\"end\"".into(),
                };
                let open = match &moved[0] {
                    Item::Split { i, .. } => serde_json::to_string(i).expect("item id"),
                    _ => "\"start\"".into(),
                };
                node.key = format!("{},{open},{close}", node.x);
            }
            nodes.push(node);
        }
        let olds: Vec<usize> = {
            let mut olds = vec![0; nodes.len()];
            for (old, new) in &map {
                olds[*new] = *old;
            }
            olds
        };
        for (new, old) in olds.iter().enumerate() {
            nodes[new].parent = if fresh && *old == split_node {
                None
            } else {
                self.nodes[*old].parent.and_then(|parent| map.get(&parent).copied())
            };
        }
        for new in 0..nodes.len() {
            let keys: Vec<String> = (0..nodes.len())
                .filter(|child| nodes[*child].parent == Some(new))
                .map(|child| nodes[child].key.clone())
                .collect();
            nodes[new].children = keys;
        }
        // Slices that left this block entirely are no longer children here.
        let gone: FxHashSet<String> = map.keys()
            .filter(|old| !(fresh && **old == split_node))
            .map(|old| self.nodes[*old].key.clone())
            .collect();
        for node in &mut self.nodes {
            node.children.retain(|key| !gone.contains(key));
        }
        for item in &mut moved {
            item.set_node(map[&item.node()]);
        }
        Ok(Fragment { items: moved, nodes })
    }

    /// Insert a fragment at item `at`; its top slices become children of `parent`.
    fn graft(&mut self, fragment: Fragment, at: usize, parent: usize) {
        let base = self.nodes.len();
        let Fragment { mut items, mut nodes } = fragment;
        for node in &mut nodes {
            node.parent = Some(node.parent.map_or(parent, |inner| inner + base));
        }
        let tops: Vec<String> = nodes.iter().filter(|node| node.parent == Some(parent)).map(|node| node.key.clone()).collect();
        self.nodes[parent].children.extend(tops);
        self.nodes.extend(nodes);
        for item in &mut items {
            item.set_node(item.node() + base);
        }
        self.items.splice(at..at, items);
    }
}
