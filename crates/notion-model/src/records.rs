use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{CrdtText, Result, Segment, parse_segments};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Pointer {
    pub table: String,
    pub id: String,
    #[serde(rename = "spaceId", alias = "space_id", default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<String>,
}

impl Pointer {
    pub fn new(table: impl Into<String>, id: impl Into<String>, space_id: Option<String>) -> Self {
        Self { table: table.into(), id: id.into(), space_id }
    }

    pub fn block(id: impl Into<String>, space_id: impl Into<String>) -> Self {
        Self::new("block", id, Some(space_id.into()))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub value: Value,
    pub version: u64,
    pub role: Option<String>,
}

impl Record {
    pub fn new(value: Value, role: Option<String>) -> Self {
        Self { version: value["version"].as_u64().unwrap_or_default(), value, role }
    }

    pub fn space_id(&self) -> Option<&str> {
        self.value["space_id"].as_str().or_else(|| self.value["spaceId"].as_str())
    }
}

#[derive(Clone, Debug, Default)]
pub struct RecordMap {
    tables: FxHashMap<String, FxHashMap<String, Record>>,
    /// Bumped by every change (insert, replace, remove, absorb, merge): a cheap "did anything
    /// change" signal, unlike a `Tracked` version, which moves on every mutable borrow.
    revision: u64,
}

impl RecordMap {
    pub fn new() -> Self { Self::default() }

    pub fn from_response(response: impl std::borrow::Borrow<Value>) -> Self {
        let mut map = Self::new();
        map.merge_response(response);
        map
    }

    /// How many changes the map has seen (see the field).
    pub fn revision(&self) -> u64 { self.revision }

    pub fn get(&self, table: &str, id: &str) -> Option<&Record> {
        self.tables.get(table)?.get(id)
    }

    pub fn record(&self, pointer: &Pointer) -> Option<&Record> {
        self.get(&pointer.table, &pointer.id)
    }

    pub fn insert(&mut self, pointer: Pointer, mut record: Record) -> bool {
        if self.record(&pointer).is_some_and(|old| old.version > record.version) {
            return false;
        }
        if record.space_id().is_none() && let Some(space_id) = pointer.space_id
            && let Some(object) = record.value.as_object_mut()
        {
            object.insert("space_id".into(), Value::String(space_id));
        }
        self.replace(pointer.table, pointer.id, record);
        true
    }

    pub(crate) fn replace(&mut self, table: String, id: String, record: Record) {
        self.revision += 1;
        self.tables.entry(table).or_default().insert(id, record);
    }

    pub fn remove(&mut self, table: &str, id: &str) -> Option<Record> {
        let removed = self.tables.get_mut(table)?.remove(id);
        if removed.is_some() {
            self.revision += 1;
        }
        removed
    }

    pub fn table(&self, table: &str) -> impl Iterator<Item = (&str, &Record)> {
        self.tables.get(table).into_iter().flat_map(|table| table.iter().map(|(id, record)| (id.as_str(), record)))
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str, &Record)> {
        self.tables.iter().flat_map(|(table, records)| {
            records.iter().map(move |(id, record)| (table.as_str(), id.as_str(), record))
        })
    }

    pub fn is_empty(&self) -> bool {
        self.tables.values().all(|table| table.is_empty())
    }

    /// Moves every record of `other` in, keeping strictly newer local versions (like
    /// `merge_response`). Into an empty map this is a move, without copying any record.
    pub fn absorb(&mut self, other: RecordMap) {
        let revision = self.revision.max(other.revision) + 1;
        if self.is_empty() {
            *self = other;
            self.revision = revision;
            return;
        }
        self.revision = revision;
        for (table, records) in other.tables {
            let local = self.tables.entry(table).or_default();
            for (id, record) in records {
                if local.get(&id).is_some_and(|old| old.version > record.version) {
                    continue;
                }
                local.insert(id, record);
            }
        }
    }

    /// Merge an API response or a bare record map, preserving strictly newer versions.
    pub fn merge_response(&mut self, response: impl std::borrow::Borrow<Value>) -> usize {
        let response = response.borrow();
        let mut merged = 0;
        if let Some(tables) = response.get("recordMap").unwrap_or(response).as_object() {
            for (table, records) in tables {
                if let Some(records) = records.as_object() {
                    for (id, entry) in records {
                        let Some(layer) = entry.get("value") else { continue };
                        let value = layer.get("value").filter(|_| {
                            layer.get("role").is_some() || layer.as_object().is_some_and(|m| m.len() == 1)
                        }).unwrap_or(layer);
                        let version = value["version"].as_u64().or_else(|| layer["version"].as_u64())
                            .or_else(|| entry["version"].as_u64()).unwrap_or_default();
                        if !value.is_object() || self.get(table, id).is_some_and(|old| old.version > version) {
                            continue;
                        }
                        let role = layer["role"].as_str().or_else(|| entry["role"].as_str()).map(str::to_owned);
                        let space_id = entry["spaceId"].as_str().map(str::to_owned);
                        merged += usize::from(self.insert(Pointer::new(table, id, space_id),
                            Record { value: value.clone(), version, role }));
                    }
                }
            }
        }
        merged
    }

    /// The title shown for a page-like block: its own title, or for database pages
    /// (collection_view_page / collection_view) the collection's name.
    pub fn display_title(&self, id: &str) -> String {
        let Some(record) = self.get("block", id) else { return String::new() };
        let block = Block { id, record };
        let own = block.title();
        if !own.is_empty() {
            return own;
        }
        if matches!(block.block_type(), "collection_view_page" | "collection_view") {
            let collection_id = block.collection_id().map(str::to_owned).or_else(|| {
                block.view_ids().find_map(|view| {
                    self.get("collection_view", view)
                        .and_then(|v| v.value["format"]["collection_pointer"]["id"].as_str().map(str::to_owned))
                })
            });
            if let Some(record) = collection_id.as_deref().and_then(|c| self.get("collection", c)) {
                return Collection(record).name();
            }
        }
        own
    }
    pub fn block<'a>(&'a self, id: &'a str) -> Option<Block<'a>> { Some(Block { id, record: self.get("block", id)? }) }
    pub fn space(&self, id: &str) -> Option<Space<'_>> { self.get("space", id).map(Space) }
    pub fn space_view(&self, id: &str) -> Option<SpaceView<'_>> { self.get("space_view", id).map(SpaceView) }
    pub fn team(&self, id: &str) -> Option<Team<'_>> { self.get("team", id).map(Team) }
    pub fn collection(&self, id: &str) -> Option<Collection<'_>> { self.get("collection", id).map(Collection) }
    pub fn collection_view(&self, id: &str) -> Option<CollectionView<'_>> { self.get("collection_view", id).map(CollectionView) }
}

#[derive(Clone, Copy, Debug)]
pub struct Block<'a> {
    pub id: &'a str,
    pub record: &'a Record,
}

impl<'a> Block<'a> {
    pub fn id(self) -> &'a str { self.id }
    pub fn value(self) -> &'a Value { &self.record.value }
    pub fn block_type(self) -> &'a str { self.value()["type"].as_str().unwrap_or_default() }
    pub fn parent_id(self) -> Option<&'a str> { self.value()["parent_id"].as_str() }
    pub fn parent_table(self) -> Option<&'a str> { self.value()["parent_table"].as_str() }
    pub fn content(self) -> &'a [Value] { array(&self.value()["content"]) }
    pub fn content_ids(self) -> impl DoubleEndedIterator<Item = &'a str> { ids(&self.value()["content"]) }
    pub fn alive(self) -> bool { self.value()["alive"].as_bool().unwrap_or(true) }
    pub fn properties(self) -> &'a Value { &self.value()["properties"] }
    pub fn format(self) -> &'a Value { &self.value()["format"] }
    pub fn version(self) -> u64 { self.record.version }
    pub fn space_id(self) -> Option<&'a str> { self.record.space_id() }
    pub fn pointer(self) -> Pointer { Pointer::new("block", self.id, self.space_id().map(str::to_owned)) }
    pub fn crdt_data(self) -> Option<&'a Value> { self.value().get("crdt_data").filter(|value| !value.is_null()) }
    pub fn has_crdt(self) -> bool { self.crdt_data().is_some() }
    pub fn crdt(self) -> Result<CrdtText> { CrdtText::from_data(&self.value()["crdt_data"]) }
    pub fn title_segments(self) -> Vec<Segment> { parse_segments(&self.properties()["title"]) }
    pub fn title(self) -> String { title(&self.properties()["title"]) }
    pub fn icon(self) -> Option<&'a str> { self.format()["page_icon"].as_str() }
    pub fn cover(self) -> Option<&'a str> { self.format()["page_cover"].as_str() }
    pub fn checked(self) -> bool { self.properties()["checked"][0][0].as_str() == Some("Yes") }
    pub fn collection_id(self) -> Option<&'a str> {
        self.value()["collection_id"].as_str().or_else(|| self.format()["collection_pointer"]["id"].as_str())
    }
    pub fn view_ids(self) -> impl DoubleEndedIterator<Item = &'a str> { ids(&self.value()["view_ids"]) }
    /// The target page/database block of a `link_to_page` or Notion's newer `alias` block.
    pub fn linked_page_id(self) -> Option<&'a str> {
        match self.block_type() {
            "link_to_page" => [
                self.value()["link_to_page"]["page_id"].as_str(),
                self.format()["link_to_page"]["page_id"].as_str(),
                self.format()["link_to_page"]["id"].as_str(),
                self.format()["link_to_page_id"].as_str(),
                self.value()["link_to_page_id"].as_str(),
                self.properties()["page_id"][0][0].as_str(),
            ]
            .into_iter()
            .flatten()
            .next(),
            "alias" => [
                self.format()["alias_pointer"]["id"].as_str(),
                self.value()["alias_pointer"]["id"].as_str(),
                self.format()["alias_pointer_id"].as_str(),
                self.value()["alias_pointer_id"].as_str(),
            ]
            .into_iter()
            .flatten()
            .next(),
            _ => None,
        }
    }
    /// Page ids mentioned anywhere in the block's rich-text properties or CRDT text.
    pub fn mentioned_page_ids(self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(properties) = self.properties().as_object() {
            for value in properties.values() {
                for segment in value.as_array().into_iter().flatten() {
                    for mark in segment[1].as_array().into_iter().flatten() {
                        if mark[0].as_str() == Some("p")
                            && let Some(id) = mark[1].as_str()
                        {
                            out.push(id.to_owned());
                        }
                    }
                }
            }
        }
        if let Ok(crdt) = self.crdt() {
            for span in crdt.spans() {
                if let crate::Mark::Page { id, .. } = span.mark {
                    out.push(id);
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }
}

fn array(value: &Value) -> &[Value] { value.as_array().map_or(&[], Vec::as_slice) }

fn ids(value: &Value) -> impl DoubleEndedIterator<Item = &str> {
    array(value).iter().filter_map(|value| value.as_str().or_else(|| value["id"].as_str()))
}

fn title(value: &Value) -> String {
    value.as_str().map(str::to_owned).unwrap_or_else(|| {
        array(value).iter().filter_map(|segment| segment[0].as_str()).collect()
    })
}

#[derive(Clone, Copy, Debug)]
pub struct Space<'a>(pub &'a Record);
impl<'a> Space<'a> {
    pub fn name(self) -> Option<&'a str> { self.0.value["name"].as_str() }
    pub fn icon(self) -> Option<&'a str> { self.0.value["icon"].as_str() }
}

#[derive(Clone, Copy, Debug)]
pub struct SpaceView<'a>(pub &'a Record);
impl<'a> SpaceView<'a> {
    pub fn space_id(self) -> Option<&'a str> { self.0.space_id() }
    pub fn private_pages(self) -> impl DoubleEndedIterator<Item = &'a str> { ids(&self.0.value["private_pages"]) }
    pub fn bookmarked_pages(self) -> impl DoubleEndedIterator<Item = &'a str> { ids(&self.0.value["bookmarked_pages"]) }
    pub fn joined_teams(self) -> impl DoubleEndedIterator<Item = &'a str> { ids(&self.0.value["joined_teams"]) }
}

#[derive(Clone, Copy, Debug)]
pub struct Team<'a>(pub &'a Record);
impl<'a> Team<'a> {
    pub fn name(self) -> String { title(&self.0.value["name"]) }
    pub fn icon(self) -> Option<&'a str> { self.0.value["icon"].as_str() }
    pub fn pages(self) -> impl DoubleEndedIterator<Item = &'a str> { ids(&self.0.value["team_pages"]) }
}

#[derive(Clone, Copy, Debug)]
pub struct Collection<'a>(pub &'a Record);
impl<'a> Collection<'a> {
    pub fn schema(self) -> Option<&'a serde_json::Map<String, Value>> { self.0.value["schema"].as_object() }
    pub fn name(self) -> String { title(&self.0.value["name"]) }
    pub fn icon(self) -> Option<&'a str> {
        self.0.value["icon"]
            .as_str()
            .filter(|icon| !icon.is_empty())
            .or_else(|| self.0.value["format"]["page_icon"].as_str().filter(|icon| !icon.is_empty()))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CollectionView<'a>(pub &'a Record);
impl<'a> CollectionView<'a> {
    pub fn view_type(self) -> Option<&'a str> { self.0.value["type"].as_str() }
    pub fn name(self) -> String { title(&self.0.value["name"]) }
    pub fn columns(self) -> &'a [Value] { array(&self.0.value["format"]["table_properties"]) }
    pub fn query(self) -> &'a Value { &self.0.value["query2"] }
}
