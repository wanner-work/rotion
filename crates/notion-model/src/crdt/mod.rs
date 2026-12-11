//! Notion CRDT format 1. Wire lengths and counters use UTF-16 code units
//! (JavaScript string indexing); model offsets are UTF-8 bytes on scalar boundaries.

mod edit;
mod movement;

use std::ops::Range;
use std::sync::{Arc, Mutex};

use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{Mark, ModelError, Result, Segment, Span};

/// A session's CRDT identity. Clones share the counters this session already spent, so a
/// counter is never reused even when the local copy of a text falls back to an older
/// server state (an id Notion already holds is rejected: "Text slice already contains ID").
#[derive(Clone, Debug)]
pub struct ClientId(String, Arc<Mutex<FxHashMap<String, u64>>>);

impl PartialEq for ClientId {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl Eq for ClientId {}

impl std::hash::Hash for ClientId {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

impl Default for ClientId {
    fn default() -> Self {
        Self::new()
    }
}

impl ClientId {
    pub fn new() -> Self {
        let uuid = Uuid::new_v4();
        // Twelve random base64url digits: avoid the fixed UUID version and variant bits.
        let bytes = uuid.as_bytes();
        Self::from(base64url(bytes[..6].iter().chain(&bytes[9..12]).copied()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The first counter after everything this session spent in text instance `x`.
    fn spent(&self, x: &str) -> u64 {
        self.1.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(x).copied().unwrap_or(0)
    }

    fn spend(&self, x: &str, end: u64) {
        let mut spent = self.1.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let entry = spent.entry(x.to_owned()).or_insert(0);
        *entry = (*entry).max(end);
    }
}

impl From<&str> for ClientId {
    fn from(value: &str) -> Self {
        Self::from(value.to_owned())
    }
}

impl From<String> for ClientId {
    fn from(value: String) -> Self {
        Self(value, Arc::default())
    }
}

/// Notion's ID alphabet: base64 with `_` for 62 and `-` for 63 (the reverse of RFC 4648 base64url).
/// Verified against server-derived text instance ids (fixtures SUMMARY4, e.g. "OIP-nX4t0fbK-WtNpLBq0g").
fn base64url(bytes: impl Iterator<Item = u8>) -> String {
    const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-";
    let mut output = String::new();
    let mut bits = 0;
    let mut pending = 0u32;
    for byte in bytes {
        pending = (pending << 8) | u32::from(byte);
        bits += 8;
        while bits >= 6 {
            bits -= 6;
            output.push(DIGITS[((pending >> bits) & 63) as usize] as char);
        }
    }
    if bits > 0 {
        output.push(DIGITS[((pending << (6 - bits)) & 63) as usize] as char);
    }
    output
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ItemId(pub String, pub u64);

impl ItemId {
    fn offset(&self, units: u64) -> Self {
        Self(self.0.clone(), self.1 + units)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ItemRef {
    Item(ItemId),
    Boundary(Boundary),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Boundary {
    Start,
    End,
}

impl ItemRef {
    const START: Self = Self::Boundary(Boundary::Start);
    const END: Self = Self::Boundary(Boundary::End);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnchorSide {
    Before,
    After,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anchor {
    pub id: ItemRef,
    pub anchor: AnchorSide,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct CompactAnchor {
    i: ItemRef,
    a: CompactSide,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
enum CompactSide {
    #[serde(rename = "b")]
    Before,
    #[serde(rename = "a")]
    After,
}

impl From<Anchor> for CompactAnchor {
    fn from(anchor: Anchor) -> Self {
        Self {
            i: anchor.id,
            a: match anchor.anchor {
                AnchorSide::Before => CompactSide::Before,
                AnchorSide::After => CompactSide::After,
            },
        }
    }
}

impl From<&CompactAnchor> for Anchor {
    fn from(value: &CompactAnchor) -> Self {
        Self {
            id: value.i.clone(),
            anchor: match value.a {
                CompactSide::Before => AnchorSide::Before,
                CompactSide::After => AnchorSide::After,
            },
        }
    }
}

/// A formatting marker. Adds carry the annotation value (`a`, e.g. `["b"]`);
/// removes only the annotation key (`k`, e.g. `"b"` / `"hf"`), mirroring the
/// append-only wire shape: the add marker stays, the remove is appended (J1).
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Annotation {
    i: ItemId,
    s: CompactAnchor,
    e: CompactAnchor,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    a: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    k: Option<String>,
}

/// Whether an added annotation is targeted by a removeAnnotation key.
/// Colour adds use `h` for both layers, so removes address them layer-specific:
/// `hf` for the foreground, `hb` for a `*_background` value (J3; `hb` inferred).
fn key_matches(key: &str, annotation: &Value) -> bool {
    annotation[0].as_str() == Some(key)
        || (annotation[0].as_str() == Some("h")
            && annotation[1].as_str().is_some_and(|colour| {
                key == if colour.ends_with("_background") {
                    "hb"
                } else {
                    "hf"
                }
            }))
}

/// The annotationKey a removeAnnotation uses to clear `mark` (J1-J3).
fn annotation_key(mark: &Mark) -> Option<String> {
    match mark {
        Mark::Color(colour) => Some(
            if colour.ends_with("_background") {
                "hb"
            } else {
                "hf"
            }
            .into(),
        ),
        mark => mark.to_wire()[0].as_str().map(str::to_owned),
    }
}

/// Marker id order: (client, counter). Same-client counters are the captured
/// ordering; cross-client order is unverified.
fn marker_order(first: &Annotation, second: &Annotation) -> std::cmp::Ordering {
    (first.i.0.as_str(), first.i.1).cmp(&(second.i.0.as_str(), second.i.1))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "t")]
enum Item {
    // Sentinels can carry annotations: the colour remove anchors at the start
    // boundary and is stored on its `a` array (J3); the end sentinel serializes
    // an empty `b` array in captured records (J4).
    #[serde(rename = "s")]
    Start {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        b: Vec<Annotation>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        a: Vec<Annotation>,
        #[serde(skip)]
        n: usize,
    },
    #[serde(rename = "e")]
    End {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        b: Vec<Annotation>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        a: Vec<Annotation>,
        #[serde(skip)]
        n: usize,
    },
    #[serde(rename = "t")]
    Text(Run),
    /// A slice boundary (splitText). Leading in a slice that continues text from
    /// elsewhere, trailing in a slice whose continuation was moved away.
    #[serde(rename = "p", alias = "localSplit")]
    Split {
        i: ItemId, o: ItemRef,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        b: Vec<Annotation>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        a: Vec<Annotation>,
        #[serde(skip)]
        n: usize,
    },
}

impl Item {
    /// Index of the slice (tree node) this item belongs to.
    fn node(&self) -> usize {
        match self {
            Item::Start { n, .. } | Item::End { n, .. } | Item::Split { n, .. } => *n,
            Item::Text(run) => run.n,
        }
    }

    fn set_node(&mut self, node: usize) {
        match self {
            Item::Start { n, .. } | Item::End { n, .. } | Item::Split { n, .. } => *n = node,
            Item::Text(run) => run.n = node,
        }
    }

    fn marker_lists(&self) -> (&Vec<Annotation>, &Vec<Annotation>) {
        match self {
            Item::Start { b, a, .. } | Item::End { b, a, .. } | Item::Split { b, a, .. } => (b, a),
            Item::Text(run) => (&run.b, &run.a),
        }
    }

    fn visible_len(&self) -> usize {
        match self {
            Item::Text(run) => run.text().len(),
            _ => 0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Run {
    i: ItemId,
    o: ItemRef,
    l: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    c: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    b: Vec<Annotation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    a: Vec<Annotation>,
    #[serde(skip)]
    n: usize,
}

impl Run {
    fn units(&self) -> u64 {
        self.l.unsigned_abs()
    }
    fn text(&self) -> &str {
        self.c.as_deref().filter(|_| self.l >= 0).unwrap_or("")
    }
    fn contains(&self, id: &ItemId) -> bool {
        id.0 == self.i.0 && id.1 >= self.i.1 && id.1 - self.i.1 < self.units()
    }

    fn split_off(&mut self, units: u64) -> Result<Self> {
        debug_assert!(units > 0 && units < self.units());
        let c = if let Some(text) = self.c.as_mut() {
            Some(text.split_off(utf16_boundary(text, units)?))
        } else {
            None
        };
        let length = units as i64 * self.l.signum();
        let right = Self {
            i: self.i.offset(units),
            o: ItemRef::Item(self.i.offset(units - 1)),
            l: self.l - length,
            c,
            b: Vec::new(),
            a: std::mem::take(&mut self.a),
            n: self.n,
        };
        self.l = length;
        Ok(right)
    }
}

/// One slice of the server's slice tree (`crdt_data.title.n`). A block's text is the
/// depth-first concatenation of its slices; children sit at the end of their parent
/// (before its end sentinel). Each slice belongs to one text instance (`x`) and
/// carries its own search label (`l`); operations address a slice by both.
#[derive(Clone, Debug)]
struct Node {
    key: String,
    x: String,
    l: String,
    children: Vec<String>,
    parent: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct CrdtText {
    /// Identity of the root slice.
    pub text_instance_id: String,
    pub search_label: String,
    /// All slices flattened in reading order; every item knows its slice.
    items: Vec<Item>,
    nodes: Vec<Node>,
    counter_floor: u64,
}

impl CrdtText {
    /// Deterministic text instance identity for a block property.
    pub fn for_block_property(block_id: &str, property: &str) -> Self {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(format!("{block_id}/{property}").as_bytes());
        Self::with_identity(base64url(digest[..16].iter().copied()), "")
    }

    pub fn empty() -> Self {
        Self::with_identity(base64url(Uuid::new_v4().as_bytes().iter().copied()), "")
    }

    pub fn with_identity(
        text_instance_id: impl Into<String>,
        search_label: impl Into<String>,
    ) -> Self {
        let x: String = text_instance_id.into();
        let l: String = search_label.into();
        Self {
            nodes: vec![Node {
                key: format!("{x},\"start\",\"end\""),
                x: x.clone(),
                l: l.clone(),
                children: Vec::new(),
                parent: None,
            }],
            text_instance_id: x,
            search_label: l,
            counter_floor: 1,
            items: vec![
                Item::Start { b: Vec::new(), a: Vec::new(), n: 0 },
                Item::End { b: Vec::new(), a: Vec::new(), n: 0 },
            ],
        }
    }

    pub fn from_data(data: &Value) -> Result<Self> {
        Self::from_property(&data["title"])
    }

    pub fn from_property(property: &Value) -> Result<Self> {
        let root = property["r"]
            .as_str()
            .ok_or(ModelError::Crdt("missing root"))?;
        if property["n"][root].is_null() {
            return Err(ModelError::Crdt("missing root"));
        }
        let mut nodes = Vec::new();
        let mut items = Vec::new();
        expand(&property["n"], root, None, &mut nodes, &mut items, &mut FxHashSet::default())?;
        Ok(Self {
            text_instance_id: nodes[0].x.clone(),
            search_label: nodes[0].l.clone(),
            items,
            nodes,
            counter_floor: 1,
        })
    }

    pub fn to_data(&self) -> Value {
        json!({ "title": self.to_property() })
    }

    pub fn to_property(&self) -> Value {
        let mut grouped: Vec<Vec<Value>> = vec![Vec::new(); self.nodes.len()];
        for item in &self.items {
            grouped[item.node()].push(self.item_value(item));
        }
        let live: Vec<bool> = grouped.iter().enumerate().map(|(i, g)| i == 0 || !g.is_empty()).collect();
        let live_keys: FxHashSet<&str> = self.nodes.iter().enumerate()
            .filter(|(i, _)| live[*i]).map(|(_, node)| node.key.as_str()).collect();
        let mut n = serde_json::Map::new();
        for (index, node) in self.nodes.iter().enumerate() {
            if !live[index] {
                continue;
            }
            let children: Vec<&String> = node.children.iter().filter(|key| live_keys.contains(key.as_str())).collect();
            n.insert(node.key.clone(), json!({
                "s": { "x": node.x, "l": node.l, "i": grouped[index] },
                "c": children,
            }));
        }
        json!({ "r": self.nodes[0].key, "n": n })
    }

    fn item_value(&self, item: &Item) -> Value {
        let mut value = json!(item);
        let (before, after) = item.marker_lists();
        for (side, annotations) in [("b", before), ("a", after)] {
            if !annotations.is_empty() {
                value[side] = json!(annotations.iter()
                    .map(|marker| self.marker_value(item.node(), marker))
                    .collect::<Vec<_>>());
            }
        }
        value
    }

    /// Whether the text spans more than one plain start..end slice.
    pub fn is_nested(&self) -> bool {
        self.nodes.len() > 1
            || !matches!(self.items.first(), Some(Item::Start { .. }))
            || !matches!(self.items.last(), Some(Item::End { .. }))
    }

    /// Whether one of this block's slices belongs to text instance `x`.
    pub fn has_instance(&self, x: &str) -> bool {
        self.nodes.iter().any(|node| node.x == x)
    }

    /// Whether this text already holds everything `older` holds: every item and marker
    /// of `older` exists here, and what `older` deleted is deleted here too. A server copy
    /// that does not cover the local one predates changes Notion already acknowledged.
    pub fn covers(&self, older: &Self) -> bool {
        // (instance, client) -> runs as (first counter, units, deleted).
        type Runs = Vec<(u64, u64, bool)>;
        let mut units: FxHashMap<(&str, &str), Runs> = FxHashMap::default();
        let mut ids: FxHashSet<(&str, &ItemId)> = FxHashSet::default();
        for item in &self.items {
            let x = self.nodes[item.node()].x.as_str();
            match item {
                Item::Text(run) => units.entry((x, run.i.0.as_str())).or_default().push((run.i.1, run.units(), run.l < 0)),
                Item::Split { i, .. } => { ids.insert((x, i)); }
                _ => (),
            }
        }
        for (node, marker) in self.markers() {
            ids.insert((self.nodes[node].x.as_str(), &marker.i));
        }
        let items_held = older.items.iter().all(|item| {
            let x = older.nodes[item.node()].x.as_str();
            match item {
                Item::Text(run) => {
                    let ranges = units.get(&(x, run.i.0.as_str())).map(Vec::as_slice).unwrap_or_default();
                    (run.i.1..run.i.1 + run.units()).all(|unit| ranges.iter().any(|(start, len, deleted)| {
                        unit >= *start && unit < start + len && (run.l > 0 || *deleted)
                    }))
                }
                Item::Split { i, .. } => ids.contains(&(x, i)),
                _ => true,
            }
        });
        items_held && older.markers().all(|(node, marker)| ids.contains(&(older.nodes[node].x.as_str(), &marker.i)))
    }

    /// Every slice layout is editable: operations address the slice under the caret.
    pub(crate) fn require_editable(&self) -> Result<()> {
        Ok(())
    }

    pub(crate) fn require_structural_editable(&self) -> Result<()> {
        Ok(())
    }

    fn identity(&self, node: usize) -> (String, String) {
        (self.nodes[node].x.clone(), self.nodes[node].l.clone())
    }

    /// Whether item `index` is the first item of its slice.
    fn is_leading(&self, index: usize) -> bool {
        let node = self.items[index].node();
        !self.items[..index].iter().any(|item| item.node() == node)
    }

    fn byte_at(&self, index: usize) -> usize {
        self.items[..index].iter().map(Item::visible_len).sum()
    }

    pub fn visible_text(&self) -> String {
        self.runs().map(Run::text).collect()
    }

    pub fn len(&self) -> usize {
        self.runs().map(|run| run.text().len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn runs(&self) -> impl Iterator<Item = &Run> {
        self.items.iter().filter_map(|item| match item {
            Item::Text(run) => Some(run),
            _ => None,
        })
    }

    /// Every stored marker with the slice that holds it.
    fn markers(&self) -> impl Iterator<Item = (usize, &Annotation)> {
        self.items.iter().flat_map(|item| {
            let node = item.node();
            let (before, after) = item.marker_lists();
            before.iter().chain(after).map(move |marker| (node, marker))
        })
    }

    /// The wire form of a stored marker: adds keep `t:"a"` plus their value,
    /// removes serialize as `t:"r"` with only the key (J1).
    fn marker_value(&self, node: usize, marker: &Annotation) -> Value {
        let mut value = json!(marker);
        value["t"] = json!(if marker.k.is_some() { "r" } else { "a" });
        value["x"] = json!(self.nodes[node].x);
        value["l"] = json!(self.nodes[node].l);
        value
    }

    /// The visible range of a marker. Anchors resolve in the holder's text instance.
    /// A marker carried across a slice boundary (on a leading split's `b` list) has
    /// its start outside this block and starts at the boundary; an end anchor that moved
    /// to another block ends the range at the end of the holder's slice.
    fn span_of(&self, node: usize, marker: &Annotation) -> Option<Span> {
        let x = self.nodes[node].x.as_str();
        let start = match self.anchor_offset(x, &(&marker.s).into()) {
            Ok(start) => start,
            Err(_) => self.holder_offset(node, marker)?,
        };
        let end = match self.anchor_offset(x, &(&marker.e).into()) {
            Ok(end) => end,
            Err(_) => self.node_end_offset(node),
        };
        (start < end).then(|| Span {
            range: start..end,
            mark: Mark::from_wire(&marker.a),
        })
    }

    fn holder_offset(&self, node: usize, marker: &Annotation) -> Option<usize> {
        let index = self.items.iter().position(|item| {
            item.node() == node && {
                let (before, after) = item.marker_lists();
                before.iter().chain(after).any(|m| m.i == marker.i)
            }
        })?;
        Some(self.byte_at(index))
    }

    /// Byte offset just after the slice's own content (children excluded).
    fn node_end_offset(&self, node: usize) -> usize {
        let mut byte = 0;
        let mut end = 0;
        for item in &self.items {
            byte += item.visible_len();
            if item.node() == node && !matches!(item, Item::End { .. }) {
                end = byte;
            }
        }
        end
    }

    pub fn has_unsupported_marks(&self) -> bool {
        self.markers()
            .filter(|(_, marker)| marker.k.is_none())
            .any(|(node, marker)| {
                matches!(
                    Mark::from_wire(&marker.a),
                    Mark::Unknown(_) | Mark::Equation(_)
                ) && self.span_of(node, marker).is_some()
            })
    }

    /// Effective annotation runs. A mark is active on a character only if an
    /// add covers it that no later remove of a matching key covers (J1, J4).
    /// "Later" follows the Lamport counter across all clients. A new session
    /// observes existing counters before allocating its own markers; an old
    /// removal must not suppress every future add from a different session.
    /// Client id breaks ties deterministically for concurrent markers.
    pub fn spans(&self) -> Vec<Span> {
        let mut seen = FxHashSet::default();
        let mut adds: Vec<(&Annotation, Range<usize>)> = Vec::new();
        let mut removes: Vec<(&Annotation, Range<usize>)> = Vec::new();
        for (node, marker) in self.markers() {
            let Some(span) = self.span_of(node, marker) else {
                continue;
            };
            if !seen.insert((node, &marker.i)) { continue; }
            if marker.k.is_some() {
                removes.push((marker, span.range));
            } else {
                adds.push((marker, span.range));
            }
        }
        let mut result = Vec::new();
        for (add, range) in adds {
            let mut pieces = vec![range];
            let suppressed: Vec<&Range<usize>> = removes
                .iter()
                .filter(|(remove, _)| {
                    remove
                        .k
                        .as_deref()
                        .is_some_and(|key| key_matches(key, &add.a))
                        && (remove.i.1, &remove.i.0) > (add.i.1, &add.i.0)
                })
                .map(|(_, range)| range)
                .collect();
            for remove_range in suppressed {
                let mut split = Vec::new();
                for piece in pieces {
                    let first = remove_range.start.max(piece.start);
                    let last = remove_range.end.min(piece.end);
                    if first < last {
                        split.extend(
                            [piece.start..first, last..piece.end]
                                .into_iter()
                                .filter(|piece| !piece.is_empty()),
                        );
                    } else {
                        split.push(piece);
                    }
                }
                pieces = split;
            }
            result.extend(pieces.into_iter().map(|range| Span {
                mark: Mark::from_wire(&add.a),
                range,
            }));
        }
        merge_spans(result)
    }

    pub fn segments(&self) -> Vec<Segment> {
        let text = self.visible_text();
        let spans = self.spans();
        let mut boundaries = vec![0, text.len()];
        for span in &spans {
            boundaries.extend([span.range.start, span.range.end]);
        }
        boundaries.sort_unstable();
        boundaries.dedup();
        let mut result: Vec<Segment> = Vec::new();
        for range in boundaries.windows(2) {
            let marks: Vec<_> = spans
                .iter()
                .filter(|span| span.range.start <= range[0] && range[1] <= span.range.end)
                .map(|span| span.mark.clone())
                .collect();
            let chunk = &text[range[0]..range[1]];
            if let Some(last) = result.last_mut().filter(|last| last.marks == marks) {
                last.text.push_str(chunk);
            } else {
                result.push(Segment {
                    text: chunk.into(),
                    marks,
                });
            }
        }
        result
    }

    /// Whether every character of `range` currently carries `mark`; drives the
    /// toggle rule: fully marked -> removeAnnotation, otherwise addAnnotation
    /// over the whole selection, mixed included (J5).
    pub fn range_has_mark(&self, range: &Range<usize>, mark: &Mark) -> Result<bool> {
        self.check_range(range)?;
        if range.is_empty() {
            return Err(ModelError::InvalidRange);
        }
        let mut covered = range.start;
        for span in self.spans().into_iter().filter(|span| span.mark == *mark) {
            if span.range.end <= range.start || span.range.start >= range.end {
                continue;
            }
            if span.range.start > covered {
                return Ok(false);
            }
            covered = covered.max(span.range.end);
            if covered >= range.end {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Lamport clock: above every counter seen in this block's slices (and in other
    /// observed slices of the same text instances).
    pub fn next_counter(&self, _client: &ClientId) -> u64 {
        self.items
            .iter()
            .filter_map(|item| match item {
                Item::Text(run) => Some(run.i.1.saturating_add(run.units())),
                Item::Split { i, .. } => Some(i.1.saturating_add(1)),
                _ => None,
            })
            .chain(self.markers().map(|(_, marker)| marker.i.1.saturating_add(1)))
            .max()
            .unwrap_or(1).max(self.counter_floor)
    }

    pub(crate) fn counter_floor(&self) -> u64 {
        self.counter_floor
    }

    pub(crate) fn raise_counter_floor(&mut self, floor: u64) {
        self.counter_floor = self.counter_floor.max(floor);
    }

    /// Include other locally loaded slices belonging to this block's text instances.
    pub(crate) fn observe_property(&mut self, property: &Value) {
        for node in property["n"].as_object().into_iter().flat_map(|nodes| nodes.values()) {
            let Some(x) = node["s"]["x"].as_str() else { continue };
            if !self.has_instance(x) { continue; }
            if let Ok(items) = Vec::<Item>::deserialize(&node["s"]["i"]) {
                for item in items {
                    let counter = match &item {
                        Item::Text(run) => run.i.1.saturating_add(run.units()),
                        Item::Split { i, .. } => i.1.saturating_add(1),
                        _ => 1,
                    };
                    self.counter_floor = self.counter_floor.max(counter);
                    let (before, after) = item.marker_lists();
                    for marker in before.iter().chain(after) {
                        self.counter_floor = self.counter_floor.max(marker.i.1.saturating_add(1));
                    }
                }
            }
        }
    }

    fn check_range(&self, range: &Range<usize>) -> Result<()> {
        if range.start > range.end {
            return Err(ModelError::InvalidRange);
        }
        self.visible_location(range.start)?;
        self.visible_location(range.end)?;
        Ok(())
    }

    // Prefer the end of the preceding visible run. A leading or trailing
    // tombstone must not become the origin of normal typing.
    fn visible_location(&self, offset: usize) -> Result<Option<(usize, u64)>> {
        if offset == 0 {
            return Ok(None);
        }
        let mut byte = 0;
        for (index, item) in self.items.iter().enumerate() {
            if let Item::Text(run) = item {
                let text = run.text();
                if offset <= byte + text.len() && !text.is_empty() {
                    let prefix = text.get(..offset - byte).ok_or(ModelError::InvalidRange)?;
                    return Ok(Some((index, utf16_len(prefix))));
                }
                byte += text.len();
            }
        }
        Err(ModelError::InvalidRange)
    }

    /// Byte offset of an anchor within text instance `x`. The end boundary sits
    /// after the slice's own content, before any child slices.
    fn anchor_offset(&self, x: &str, anchor: &Anchor) -> Result<usize> {
        let (index, unit) = self.find(x, &anchor.id).map_err(|_| ModelError::Crdt("anchor not found"))?;
        match &self.items[index] {
            Item::End { n, .. } => Ok(self.node_end_offset(*n)),
            Item::Text(run) if run.l >= 0 => {
                let units = unit + u64::from(anchor.anchor == AnchorSide::After);
                Ok(self.byte_at(index) + utf16_boundary(run.text(), units)?)
            }
            _ => Ok(self.byte_at(index)),
        }
    }

    /// Locate an item of text instance `x`: its index and the unit offset in a run.
    fn find(&self, x: &str, reference: &ItemRef) -> Result<(usize, u64)> {
        let mine = |item: &Item| self.nodes[item.node()].x == x;
        match reference {
            ItemRef::Boundary(Boundary::Start) => self.items.iter()
                .position(|item| matches!(item, Item::Start { .. }) && mine(item))
                .map(|index| (index, 0)),
            ItemRef::Boundary(Boundary::End) => self.items.iter()
                .position(|item| matches!(item, Item::End { .. }) && mine(item))
                .map(|index| (index, 0)),
            ItemRef::Item(id) => self.items.iter().enumerate().find_map(|(index, item)| match item {
                Item::Text(run) if run.contains(id) && mine(item) => Some((index, id.1 - run.i.1)),
                Item::Split { i, .. } if id == i && mine(item) => Some((index, 0)),
                _ => None,
            }),
        }
        .ok_or(ModelError::Crdt("item not found"))
    }

    fn split_run(&mut self, index: usize, units: u64) -> Result<()> {
        if let Item::Text(run) = &mut self.items[index]
            && units > 0
            && units < run.units()
        {
            let right = run.split_off(units)?;
            self.items.insert(index + 1, Item::Text(right));
        }
        Ok(())
    }
}

/// Depth-first expansion of the slice tree. Children follow their parent's own
/// items, before its end sentinel.
fn expand(
    all: &Value,
    key: &str,
    parent: Option<usize>,
    nodes: &mut Vec<Node>,
    items: &mut Vec<Item>,
    seen: &mut FxHashSet<String>,
) -> Result<()> {
    if !seen.insert(key.to_owned()) {
        return Ok(());
    }
    let node = &all[key];
    let slice = &node["s"];
    let x = slice["x"].as_str().ok_or(ModelError::Crdt("missing textInstanceId"))?;
    let l = slice["l"].as_str().unwrap_or_default();
    let mut own = Vec::<Item>::deserialize(&slice["i"])?;
    if !matches!(own.first(), Some(Item::Start { .. } | Item::Split { .. }))
        || !matches!(own.last(), Some(Item::End { .. } | Item::Split { .. }))
    {
        return Err(ModelError::Crdt("missing start/end items"));
    }
    for item in &own {
        if let Item::Text(run) = item
            && (run.l == 0
                || run.i.1.checked_add(run.units()).is_none()
                || (run.l > 0 && utf16_len(run.text()) != run.units()))
        {
            return Err(ModelError::Crdt("invalid text run length"));
        }
    }
    let index = nodes.len();
    let children: Vec<String> = node["c"].as_array()
        .map(|c| c.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
        .unwrap_or_default();
    nodes.push(Node { key: key.into(), x: x.into(), l: l.into(), children: children.clone(), parent });
    for item in &mut own {
        item.set_node(index);
    }
    let end = if matches!(own.last(), Some(Item::End { .. })) { own.pop() } else { None };
    items.extend(own);
    for child in &children {
        if !all[child.as_str()].is_null() {
            expand(all, child, Some(index), nodes, items, seen)?;
        }
    }
    items.extend(end);
    Ok(())
}

/// Coalesce overlapping or touching runs of the same mark, keeping the spans
/// a reader works with minimal (J5 leaves two overlapping bold adds).
fn merge_spans(spans: Vec<Span>) -> Vec<Span> {
    let mut spans = spans;
    spans.sort_by(|x, y| {
        x.range
            .start
            .cmp(&y.range.start)
            .then_with(|| x.range.end.cmp(&y.range.end))
    });
    let mut result: Vec<Span> = Vec::new();
    for span in spans {
        if let Some(last) = result.last_mut()
            && last.mark == span.mark
            && span.range.start <= last.range.end
        {
            last.range.end = last.range.end.max(span.range.end);
        } else {
            result.push(span);
        }
    }
    result
}

fn utf16_len(text: &str) -> u64 {
    text.encode_utf16().count() as u64
}

fn utf16_boundary(text: &str, units: u64) -> Result<usize> {
    let mut left = units;
    for (byte, ch) in text.char_indices() {
        if left == 0 {
            return Ok(byte);
        }
        left = left
            .checked_sub(ch.len_utf16() as u64)
            .ok_or(ModelError::InvalidRange)?;
    }
    if left == 0 {
        Ok(text.len())
    } else {
        Err(ModelError::InvalidRange)
    }
}
