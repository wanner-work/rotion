//! Notion CRDT format 1. Wire lengths and counters use UTF-16 code units
//! (JavaScript string indexing); model offsets are UTF-8 bytes on scalar boundaries.

mod edit;
mod movement;

use std::ops::Range;

use rustc_hash::FxHashSet;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{Mark, ModelError, Result, Segment, Span};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ClientId(String);

impl Default for ClientId {
    fn default() -> Self { Self::new() }
}

impl ClientId {
    pub fn new() -> Self {
        let uuid = Uuid::new_v4();
        // Twelve random base64url digits: avoid the fixed UUID version and variant bits.
        let bytes = uuid.as_bytes();
        Self(base64url(bytes[..6].iter().chain(&bytes[9..12]).copied()))
    }

    pub fn as_str(&self) -> &str { &self.0 }
}

impl From<&str> for ClientId {
    fn from(value: &str) -> Self { Self(value.into()) }
}

impl From<String> for ClientId {
    fn from(value: String) -> Self { Self(value) }
}

fn base64url(bytes: impl Iterator<Item = u8>) -> String {
    const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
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
    fn offset(&self, units: u64) -> Self { Self(self.0.clone(), self.1 + units) }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ItemRef {
    Item(ItemId),
    Boundary(Boundary),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Boundary { Start, End }

impl ItemRef {
    const START: Self = Self::Boundary(Boundary::Start);
    const END: Self = Self::Boundary(Boundary::End);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnchorSide { Before, After }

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
        Self { i: anchor.id, a: match anchor.anchor { AnchorSide::Before => CompactSide::Before, AnchorSide::After => CompactSide::After } }
    }
}

impl From<&CompactAnchor> for Anchor {
    fn from(value: &CompactAnchor) -> Self {
        Self { id: value.i.clone(), anchor: match value.a {
            CompactSide::Before => AnchorSide::Before, CompactSide::After => AnchorSide::After,
        } }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Annotation {
    i: ItemId,
    s: CompactAnchor,
    e: CompactAnchor,
    a: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "t")]
enum Item {
    #[serde(rename = "s")]
    Start,
    #[serde(rename = "e")]
    End,
    #[serde(rename = "t")]
    Text(Run),
    // Stored only in optimistic records; the wire protocol creates slice boundaries with splitText.
    #[serde(rename = "localSplit")]
    Split { i: ItemId, o: ItemRef },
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
}

impl Run {
    fn units(&self) -> u64 { self.l.unsigned_abs() }
    fn text(&self) -> &str { self.c.as_deref().filter(|_| self.l >= 0).unwrap_or("") }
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
        let right = Self { i: self.i.offset(units), o: ItemRef::Item(self.i.offset(units - 1)),
            l: self.l - length, c, b: Vec::new(), a: std::mem::take(&mut self.a) };
        self.l = length;
        Ok(right)
    }
}

#[derive(Clone, Debug)]
pub struct CrdtText {
    pub text_instance_id: String,
    pub search_label: String,
    items: Vec<Item>,
}

impl CrdtText {
    pub fn empty() -> Self {
        Self::with_identity(base64url(Uuid::new_v4().as_bytes().iter().copied()), "")
    }

    pub fn with_identity(text_instance_id: impl Into<String>, search_label: impl Into<String>) -> Self {
        Self { text_instance_id: text_instance_id.into(), search_label: search_label.into(), items: vec![Item::Start, Item::End] }
    }

    pub fn from_data(data: &Value) -> Result<Self> {
        Self::from_property(&data["title"])
    }

    pub fn from_property(property: &Value) -> Result<Self> {
        let root = property["r"].as_str().ok_or(ModelError::Crdt("missing root"))?;
        let node = &property["n"][root];
        if node["c"].as_array().is_some_and(|children| !children.is_empty()) {
            return Err(ModelError::Crdt("unrecognized nested text slices"));
        }
        let slice = &node["s"];
        let text_instance_id = slice["x"].as_str().ok_or(ModelError::Crdt("missing textInstanceId"))?;
        let items = Vec::<Item>::deserialize(&slice["i"])?;
        if !matches!(items.first(), Some(Item::Start)) || !matches!(items.last(), Some(Item::End)) {
            return Err(ModelError::Crdt("missing start/end items"));
        }
        for item in &items {
            if let Item::Text(run) = item
                && (run.l == 0 || run.i.1.checked_add(run.units()).is_none()
                    || (run.l > 0 && utf16_len(run.text()) != run.units()))
            {
                return Err(ModelError::Crdt("invalid text run length"));
            }
        }
        Ok(Self { text_instance_id: text_instance_id.into(),
            search_label: slice["l"].as_str().unwrap_or_default().into(), items })
    }

    pub fn to_data(&self) -> Value { json!({ "title": self.to_property() }) }

    pub fn to_property(&self) -> Value {
        let root = format!("{},\"start\",\"end\"", self.text_instance_id);
        let items: Vec<Value> = self.items.iter().map(|item| {
            let mut value = json!(item);
            if let Item::Text(run) = item {
                for (side, annotations) in [("b", &run.b), ("a", &run.a)] {
                    if !annotations.is_empty() {
                        value[side] = json!(annotations.iter().map(|marker| {
                            let mut value = json!(marker);
                            value["t"] = json!("a");
                            value["x"] = json!(self.text_instance_id);
                            value["l"] = json!(self.search_label);
                            value
                        }).collect::<Vec<_>>());
                    }
                }
            }
            value
        }).collect();
        json!({ "r": root, "n": { (root): { "s": {
            "x": self.text_instance_id, "l": self.search_label, "i": items
        }, "c": [] } } })
    }

    pub fn visible_text(&self) -> String { self.runs().map(Run::text).collect() }

    pub fn len(&self) -> usize { self.runs().map(|run| run.text().len()).sum() }

    pub fn is_empty(&self) -> bool { self.len() == 0 }

    fn runs(&self) -> impl Iterator<Item = &Run> {
        self.items.iter().filter_map(|item| match item { Item::Text(run) => Some(run), _ => None })
    }

    fn markers(&self) -> impl Iterator<Item = &Annotation> {
        self.runs().flat_map(|run| run.b.iter().chain(&run.a))
    }

    fn span_of(&self, marker: &Annotation) -> Option<Span> {
        let start = self.anchor_offset(&(&marker.s).into()).ok()?;
        let end = self.anchor_offset(&(&marker.e).into()).ok()?;
        (start < end).then(|| Span { range: start..end, mark: Mark::from_wire(&marker.a) })
    }

    pub fn has_unsupported_marks(&self) -> bool {
        self.markers().any(|marker| {
            matches!(Mark::from_wire(&marker.a), Mark::Unknown(_) | Mark::Equation(_))
                && self.span_of(marker).is_some()
        })
    }

    pub fn spans(&self) -> Vec<Span> {
        let mut seen = FxHashSet::default();
        self.markers().filter(|marker| seen.insert(&marker.i)).filter_map(|marker| self.span_of(marker)).collect()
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
            let marks: Vec<_> = spans.iter().filter(|span| span.range.start <= range[0] && range[1] <= span.range.end)
                .map(|span| span.mark.clone()).collect();
            let chunk = &text[range[0]..range[1]];
            if let Some(last) = result.last_mut().filter(|last| last.marks == marks) {
                last.text.push_str(chunk);
            } else {
                result.push(Segment { text: chunk.into(), marks });
            }
        }
        result
    }

    pub fn next_counter(&self, client: &ClientId) -> u64 {
        self.items.iter().filter_map(|item| match item {
            Item::Text(run) if run.i.0 == client.0 => Some(run.i.1 + run.units()),
            Item::Split { i, .. } if i.0 == client.0 => Some(i.1 + 1),
            _ => None,
        }).chain(self.markers().filter(|marker| marker.i.0 == client.0).map(|marker| marker.i.1 + 1))
            .max().unwrap_or(1)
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

    fn anchor_offset(&self, anchor: &Anchor) -> Result<usize> {
        let id = match &anchor.id {
            ItemRef::Boundary(Boundary::Start) => return Ok(0),
            ItemRef::Boundary(Boundary::End) => return Ok(self.len()),
            ItemRef::Item(id) => id,
        };
        let mut byte = 0;
        for item in &self.items {
            match item {
                Item::Text(run) if run.contains(id) => {
                    if run.l < 0 {
                        return Ok(byte);
                    }
                    let units = id.1 - run.i.1 + u64::from(anchor.anchor == AnchorSide::After);
                    return Ok(byte + utf16_boundary(run.text(), units)?);
                }
                Item::Text(run) => byte += run.text().len(),
                Item::Split { i, .. } if i == id => return Ok(byte),
                _ => (),
            }
        }
        Err(ModelError::Crdt("anchor not found"))
    }

    fn find(&self, reference: &ItemRef) -> Result<(usize, u64)> {
        match reference {
            ItemRef::Boundary(Boundary::Start) => Ok((0, 0)),
            ItemRef::Boundary(Boundary::End) => Ok((self.items.len() - 1, 0)),
            ItemRef::Item(id) => self.items.iter().enumerate().find_map(|(index, item)| match item {
                Item::Text(run) if run.contains(id) => Some((index, id.1 - run.i.1)),
                Item::Split { i, .. } if id == i => Some((index, 0)),
                _ => None,
            }).ok_or(ModelError::Crdt("item not found")),
        }
    }

    fn split_run(&mut self, index: usize, units: u64) -> Result<()> {
        if let Item::Text(run) = &mut self.items[index] && units > 0 && units < run.units() {
            let right = run.split_off(units)?;
            self.items.insert(index + 1, Item::Text(right));
        }
        Ok(())
    }
}

fn utf16_len(text: &str) -> u64 { text.encode_utf16().count() as u64 }

fn utf16_boundary(text: &str, units: u64) -> Result<usize> {
    let mut left = units;
    for (byte, ch) in text.char_indices() {
        if left == 0 {
            return Ok(byte);
        }
        left = left.checked_sub(ch.len_utf16() as u64).ok_or(ModelError::InvalidRange)?;
    }
    if left == 0 { Ok(text.len()) } else { Err(ModelError::InvalidRange) }
}
