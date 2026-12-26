//! Endpoint methods.
//!
//! All methods return serde_json::Value: the record model (merging the
//! doubly-nested 'value.value' records) lives in notion-model, which this
//! crate must not depend on. All methods block; run them on ApiWorker.

use serde_json::{Value, json};

use crate::bodies::*;
use crate::client::Client;
use crate::error::Error;
use crate::transport::{Method, encode_multipart_form_data};

/// Hard cap on chunk iterations in load_all_page_chunks (defensive loop).
const MAX_PAGE_CHUNKS: u32 = 200;
/// Follow-up record requests after the chunks: max block ids per
/// syncRecordValuesSpaceInitial call (the browser batches ~100).
const MISSING_BATCH: usize = 100;
/// Follow-up rounds: each round walks the tree again over what the previous
/// round loaded, so parents that arrive late still get their children.
const MAX_MISSING_ROUNDS: u32 = 8;
/// Hard cap on follow-up block records fetched for one page load.
const MAX_MISSING_BLOCKS: usize = 2_000;

/// Parameters of [Client::query_collection_legacy].
pub struct LegacyQuery<'a> {
    pub collection_id: &'a str,
    pub collection_view_id: &'a str,
    pub space_id: &'a str,
    /// Explicit sort, e.g. [{"property":"title","direction":"descending"}].
    pub sort: Option<&'a Value>,
    pub search_query: &'a str,
    pub limit: u32,
    pub user_time_zone: &'a str,
}

/// The block ids reachable from `page_id`'s content tree that `merged`
/// does not hold: breadth-first through the `content` of every loaded,
/// alive block -- tables, toggles (open or not), column_list/column,
/// callouts, quotes, lists, synced blocks -- except child pages, whose
/// bodies belong to their own page loads. `skip` holds ids that were
/// already requested but not answered; they are not asked for twice.
fn missing_tree_blocks(
    merged: &Value,
    page_id: &str,
    skip: &std::collections::HashSet<String>,
) -> Vec<String> {
    let blocks = merged.get("block").and_then(|table| table.as_object());
    let mut queue = std::collections::VecDeque::new();
    queue.push_back(page_id.to_owned());
    let mut visited = std::collections::HashSet::from([page_id.to_owned()]);
    let mut missing = Vec::new();
    while let Some(id) = queue.pop_front() {
        let Some(entry) = blocks.and_then(|blocks| blocks.get(&id)) else {
            // Without the page record there is no tree to walk; a missing
            // child below a loaded parent is worth one backfill request.
            if id != page_id && !skip.contains(&id) {
                missing.push(id);
            }
            continue;
        };
        let Some(record) = record_value(entry)
            .filter(|record| record.as_object().is_some_and(|r| !r.is_empty()))
        else {
            continue;
        };
        // Deleted blocks keep their place in the parent, but nothing below
        // them is worth fetching.
        if record["alive"].as_bool() == Some(false) {
            continue;
        }
        // A nested page renders as its own page, not as content here.
        if id != page_id && record["type"].as_str() == Some("page") {
            continue;
        }
        for child in record.get("content").and_then(Value::as_array).into_iter().flatten() {
            let Some(child) = child.as_str() else { continue };
            if !visited.insert(child.to_owned()) {
                continue;
            }
            match blocks.and_then(|blocks| blocks.get(child)) {
                Some(entry) => {
                    if record_value(entry)
                        .is_some_and(|record| record["alive"].as_bool() != Some(false))
                    {
                        queue.push_back(child.to_owned());
                    }
                }
                None => {
                    if !skip.contains(child) {
                        missing.push(child.to_owned());
                    }
                }
            }
        }
    }
    missing
}

/// The record payload of a recordMap entry, in the doubly-nested
/// (`value.value`, with `role`) or single-nested (`value`) shape Notion
/// sends (same shapes `notion-model`'s merge accepts).
fn record_value(entry: &Value) -> Option<&Value> {
    let layer = entry.get("value")?;
    Some(
        layer
            .get("value")
            .filter(|_| {
                layer.get("role").is_some()
                    || layer.as_object().is_some_and(|map| map.len() == 1)
            })
            .unwrap_or(layer),
    )
}

impl Client {
    // ------------------------------------------------------------------
    // Workspaces / sidebar (capture B-sidebar.json)
    // ------------------------------------------------------------------

    /// POST getSpacesInitial: all workspaces, space views and user records.
    pub fn get_spaces_initial(&self) -> Result<Value, Error> {
        self.post_json("getSpacesInitial", &json!({}), &[])
    }

    /// POST getSidebarSections: section order + sidebar_section records.
    pub fn get_sidebar_sections(&self, space_id: &str) -> Result<Value, Error> {
        self.post_json(
            "getSidebarSections",
            &get_sidebar_sections_body(space_id),
            &[],
        )
    }

    /// POST loadUserContent: big bootstrap recordMap (user + spaces).
    pub fn load_user_content(&self) -> Result<Value, Error> {
        self.post_json("loadUserContent", &json!({}), &[])
    }

    /// POST getTeamsV2: the teams (teamspaces) of the active user.
    pub fn get_teams_v2(&self, space_id: &str) -> Result<Value, Error> {
        let session = self.session();
        self.post_json(
            "getTeamsV2",
            &get_teams_v2_body(space_id, &session.user_id),
            &[],
        )
    }

    // ------------------------------------------------------------------
    // Records (capture A-page-load.json)
    // ------------------------------------------------------------------

    /// POST syncRecordValuesMain: user-scoped tables (notion_user,
    /// user_settings, user_root). Follows the active space as spacePointer.
    pub fn sync_record_values_main(&self, requests: &[SyncRecordRequest]) -> Result<Value, Error> {
        let space_id = self.space_id_or_err()?;
        let body = sync_record_values_body(requests, &space_id);
        self.post_json("syncRecordValuesMain", &body, &[])
    }

    /// POST syncRecordValuesSpaceInitial: space records. The response can be
    /// empty ('recordMap' without tables) and carry 'fanoutData'; every
    /// fanout entry is then followed via POST syncRecordValuesSpaceFanout
    /// with its 'x-notion-cell' header, and the fanout recordMaps are
    /// merged into the returned recordMap (capture A-page-load.json and
    /// SUMMARY2 section A).
    pub fn sync_record_values_space_initial(
        &self,
        requests: &[SyncRecordRequest],
    ) -> Result<Value, Error> {
        let space_id = self.space_id_or_err()?;
        self.sync_record_values_for_space(&space_id, requests)
    }

    /// Fetch records for a specific workspace without changing the shared active space.
    pub fn sync_record_values_for_space(
        &self,
        space_id: &str,
        requests: &[SyncRecordRequest],
    ) -> Result<Value, Error> {
        let headers = [
            ("x-notion-space-id", space_id.to_owned()),
            ("x-notion-cell-hint", space_id.to_owned()),
            ("x-notion-cell-hint-source", "space-id-mapping".to_owned()),
        ];
        let body = sync_record_values_body(requests, space_id);
        let response = self.post_json("syncRecordValuesSpaceInitial", &body, &headers)?;
        self.follow_fanout(response, &headers)
    }

    /// The image URL of a workspace's custom emoji (record `custom_emoji`, field `url`),
    /// referenced as `notion://custom_emoji/<space_id>/<emoji_id>` in icons.
    /// `None` when the record is missing or has no URL.
    pub fn custom_emoji_url(&self, space_id: &str, emoji_id: &str) -> Result<Option<String>, Error> {
        let request = SyncRecordRequest::new("custom_emoji", emoji_id, Some(space_id.to_owned()), -1);
        let response = self.sync_record_values_for_space(space_id, &[request])?;
        Ok(response["recordMap"]["custom_emoji"]
            .get(emoji_id)
            .and_then(record_value)
            .and_then(|value| value["url"].as_str())
            .filter(|url| !url.is_empty())
            .map(str::to_owned))
    }

    /// Follows the 'fanoutData' array of an empty syncRecordValues response.
    /// Each entry carries the next request body and extra headers (at least
    /// 'x-notion-cell'); responses merge into one recordMap.
    fn follow_fanout(
        &self,
        mut response: Value,
        base_headers: &[(&str, String)],
    ) -> Result<Value, Error> {
        let fanouts = response
            .get("fanoutData")
            .and_then(|f| f.as_array())
            .cloned()
            .unwrap_or_default();
        if fanouts.is_empty() {
            return Ok(response);
        }
        let mut merged = response
            .get("recordMap")
            .cloned()
            .unwrap_or_else(|| json!({}));
        for fanout in &fanouts {
            if let Some(space) = base_headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("x-notion-space-id"))
                .map(|(_, value)| value)
                && let Some(cell) = fanout["headers"]["x-notion-cell"].as_str()
            {
                self.space_cells
                    .lock()
                    .unwrap()
                    .insert(space.clone(), cell.to_owned());
            }
            let request_body = fanout
                .get("request")
                .cloned()
                .ok_or_else(|| Error::BadResponse("fanoutData without request body".into()))?;
            let mut extra_headers: Vec<(&str, String)> = base_headers.to_vec();
            if let Some(headers) = fanout.get("headers").and_then(|h| h.as_object()) {
                for (name, value) in headers {
                    if let Some(value) = value.as_str() {
                        // Borrow into 'static-ish lifetime via the tuple.
                        extra_headers.push((name.as_str(), value.to_string()));
                    }
                }
            }
            let fanout_response =
                self.post_json("syncRecordValuesSpaceFanout", &request_body, &extra_headers)?;
            if let Some(record_map) = fanout_response.get("recordMap") {
                merge_record_map(&mut merged, record_map);
            }
        }
        // Replace the recordMap and drop fanoutData from the combined answer.
        response["recordMap"] = merged;
        if let Some(map) = response.as_object_mut() {
            map.remove("fanoutData");
        }
        Ok(response)
    }

    // ------------------------------------------------------------------
    // Pages (capture A-page-load.json "direct")
    // ------------------------------------------------------------------

    /// POST loadCachedPageChunkV2: {"page":{"id},"cursor",...}. The web
    /// client often aborts this request, but it works when called directly.
    /// Response: {"cursors":[], "recordMap", ...}; an empty 'cursors' array
    /// means the page is fully loaded.
    pub fn load_cached_page_chunk_v2(&self, page_id: &str, cursor: &Value) -> Result<Value, Error> {
        let body = load_cached_page_chunk_v2_body(page_id, cursor);
        self.post_json("loadCachedPageChunkV2", &body, &[])
    }

    /// POST loadPageChunk (fallback): classic shape with chunkNumber.
    /// Response: {"cursor":{"stack":[]}, "recordMap"}.
    pub fn load_page_chunk(
        &self,
        page_id: &str,
        limit: u32,
        cursor: &Value,
        chunk_number: u32,
    ) -> Result<Value, Error> {
        let body = load_page_chunk_body(page_id, limit, cursor, chunk_number);
        self.post_json("loadPageChunk", &body, &[])
    }

    /// Loads ALL chunks of a page and merges the recordMaps into one
    /// {"recordMap": {...}} answer, then backfills every block the chunks
    /// left out (see [Self::fetch_missing_tree_blocks]).
    ///
    /// Tries loadCachedPageChunkV2 first (cursors come back as an array);
    /// when that endpoint fails outright, falls back to loadPageChunk
    /// (single cursor + chunkNumber). Notion aborts its own v2 requests
    /// sometimes; we simply keep going with whichever endpoint works.
    pub fn load_all_page_chunks(&self, page_id: &str, limit: u32) -> Result<Value, Error> {
        let mut merged = json!({});
        // --- V2 loop -------------------------------------------------
        let mut use_v2 = true;
        let mut cursor = json!({"stack": []});
        let mut chunks = 0u32;
        'chunks: loop {
            if chunks >= MAX_PAGE_CHUNKS {
                break;
            }
            if use_v2 {
                match self.load_cached_page_chunk_v2(page_id, &cursor) {
                    Ok(response) => {
                        if let Some(record_map) = response.get("recordMap") {
                            merge_record_map(&mut merged, record_map);
                        }
                        let cursors = response
                            .get("cursors")
                            .and_then(|c| c.as_array())
                            .cloned()
                            .unwrap_or_default();
                        match cursors.first() {
                            Some(next) if next != &cursor => {
                                cursor = next.clone();
                                chunks += 1;
                                continue 'chunks;
                            }
                            // No next cursor, or the server repeats the one
                            // we just sent: the page is fully loaded.
                            _ => break 'chunks,
                        }
                    }
                    Err(e) => {
                        // One transport-level hiccup and we switch once and
                        // for all to the legacy endpoint.
                        if e.is_retryable_transport() {
                            use_v2 = false;
                            continue;
                        }
                        return Err(e);
                    }
                }
            }
            // --- legacy loadPageChunk loop ------------------------------
            let mut chunk_number = chunks;
            loop {
                if chunk_number >= MAX_PAGE_CHUNKS {
                    break;
                }
                let response = self.load_page_chunk(page_id, limit, &cursor, chunk_number)?;
                if let Some(record_map) = response.get("recordMap") {
                    merge_record_map(&mut merged, record_map);
                }
                let stack = response
                    .get("cursor")
                    .and_then(|c| c.get("stack"))
                    .and_then(|s| s.as_array())
                    .cloned()
                    .unwrap_or_default();
                // An empty stack ends the page; a cursor echoing the one we
                // just sent means the server is stuck: stop either way
                // instead of paging the same chunk until the cap.
                if stack.is_empty() || response["cursor"] == cursor {
                    break 'chunks;
                }
                cursor = response["cursor"].clone();
                chunk_number += 1;
            }
            break;
        }
        let merged = self.fetch_missing_tree_blocks(page_id, merged)?;
        Ok(json!({"recordMap": merged}))
    }

    /// Backfills the blocks the chunks left out.
    ///
    /// The chunk endpoints answer with the page and its direct children
    /// but sometimes without the children of container blocks -- simple-table
    /// rows, collapsed toggles, column lists, synced blocks. The browser
    /// backfills those from the record-values endpoint; so does this walk:
    /// every block id reachable from the page's content tree that `merged`
    /// does not hold yet is fetched via syncRecordValuesSpaceInitial (which
    /// follows fanoutData) in batches of [MISSING_BATCH], and every response
    /// recordMap is merged so later rounds see the newly loaded parents.
    /// Ids the server does not answer (deleted blocks) are requested once
    /// only; [MAX_MISSING_ROUNDS] rounds and [MAX_MISSING_BLOCKS] records
    /// keep the loop bounded. Runs on the worker like the chunks themselves;
    /// the single merged answer is applied like any other response.
    fn fetch_missing_tree_blocks(
        &self,
        page_id: &str,
        mut merged: Value,
    ) -> Result<Value, Error> {
        // syncRecordValues needs an active space; without one the chunks are
        // everything this load can get, and the page still renders.
        let Ok(space_id) = self.space_id_or_err() else {
            return Ok(merged);
        };
        let mut requested = std::collections::HashSet::new();
        let mut fetched = 0usize;
        for _ in 0..MAX_MISSING_ROUNDS {
            if fetched >= MAX_MISSING_BLOCKS {
                break;
            }
            let missing = missing_tree_blocks(&merged, page_id, &requested);
            if missing.is_empty() {
                break;
            }
            for batch in missing.chunks(MISSING_BATCH) {
                let requests: Vec<SyncRecordRequest> = batch
                    .iter()
                    .map(|id| {
                        requested.insert(id.clone());
                        SyncRecordRequest::new("block", id, Some(space_id.clone()), -1)
                    })
                    .collect();
                fetched += batch.len();
                let response = self.sync_record_values_space_initial(&requests)?;
                if let Some(record_map) = response.get("recordMap") {
                    merge_record_map(&mut merged, record_map);
                }
                if fetched >= MAX_MISSING_BLOCKS {
                    break;
                }
            }
        }
        Ok(merged)
    }

    // ------------------------------------------------------------------
    // Search (captures G-search.json and 18a-mention.json)
    // ------------------------------------------------------------------

    /// POST search with the quick_find body (Cmd+P). Generates a fresh
    /// search session id and flow number per call.
    pub fn search_quick_find(
        &self,
        query: &str,
        space_id: &str,
        excluded_block_ids: &[&str],
        recent_pages: &[RecentPage],
    ) -> Result<Value, Error> {
        let session_id = uuid::Uuid::new_v4().to_string();
        let flow = self.next_search_flow_number();
        let body = search_quick_find_body(
            query,
            space_id,
            excluded_block_ids,
            recent_pages,
            &session_id,
            flow,
        );
        self.post_json("search", &body, &[])
    }

    /// POST search with the mention_menu body (the "@" menu).
    pub fn search_mention_menu(
        &self,
        query: &str,
        space_id: &str,
        excluded_block_ids: &[&str],
        recently_mentioned_page_ids: &[&str],
        recent_pages: &[RecentPage],
    ) -> Result<Value, Error> {
        let session_id = uuid::Uuid::new_v4().to_string();
        let flow = self.next_search_flow_number();
        let body = search_mention_menu_body(
            query,
            space_id,
            excluded_block_ids,
            recently_mentioned_page_ids,
            recent_pages,
            &session_id,
            flow,
        );
        self.post_json("search", &body, &[])
    }

    // ------------------------------------------------------------------
    // Databases (capture C-inline-database.json)
    // ------------------------------------------------------------------

    /// POST queryCollection?src=initial_load: filter and sort come from the
    /// stored view server-side (collection_view.query2).
    pub fn query_collection_initial_load(
        &self,
        collection_view_id: &str,
        collection_view_block_id: &str,
        space_id: &str,
        user_time_zone: &str,
    ) -> Result<Value, Error> {
        let body = query_collection_initial_load_body(
            collection_view_id,
            collection_view_block_id,
            space_id,
            user_time_zone,
        );
        self.post_json("queryCollection?src=initial_load", &body, &[])
    }

    /// POST queryCollection with the view's compiled request (from the initial
    /// load's `compiledRequest`) and a larger limit: "Load more".
    pub fn query_collection_more(&self, compiled_request: &Value, limit: u32) -> Result<Value, Error> {
        let body = query_collection_more_body(compiled_request, limit);
        self.post_json("queryCollection", &body, &[])
    }

    /// POST queryCollection with the legacy loader body (explicit reducer,
    /// sort and search query). Both 'collection' and 'source' key variants
    /// work server-side; we send the 'collection' variant.
    pub fn query_collection_legacy(&self, query: LegacyQuery) -> Result<Value, Error> {
        let body = query_collection_legacy_body(
            query.collection_id,
            query.collection_view_id,
            query.space_id,
            query.sort,
            query.search_query,
            query.limit,
            query.user_time_zone,
        );
        self.post_json("queryCollection", &body, &[])
    }

    // ------------------------------------------------------------------
    // Files (captures D-upload.json; getSignedFileUrls has no capture)
    // ------------------------------------------------------------------

    /// POST getSignedFileUrls: signed download urls for secure files.
    pub fn get_signed_file_urls(&self, urls: &[Value]) -> Result<Value, Error> {
        let body = get_signed_file_urls_body(urls);
        self.post_json("getSignedFileUrls", &body, &[])
    }

    /// Sign files in a specified space without changing the shared active space.
    pub fn get_signed_file_urls_for_space(
        &self,
        space_id: &str,
        urls: &[Value],
    ) -> Result<Value, Error> {
        let headers = [
            ("x-notion-space-id", space_id.to_owned()),
            ("x-notion-cell-hint", space_id.to_owned()),
            ("x-notion-cell-hint-source", "space-id-mapping".to_owned()),
        ];
        self.post_json(
            "getSignedFileUrls",
            &get_signed_file_urls_body(urls),
            &headers,
        )
    }

    /// POST getUploadSpaceFileUrl: presigned POST/PUT data for an upload.
    /// 'record_table'/'record_id' point at the block the file belongs to.
    pub fn get_upload_space_file_url(
        &self,
        name: &str,
        content_type: &str,
        content_length: u64,
        record_table: &str,
        record_id: &str,
        space_id: &str,
    ) -> Result<Value, Error> {
        let body = get_upload_space_file_url_body(
            name,
            content_type,
            content_length,
            record_table,
            record_id,
            space_id,
        );
        self.post_json("getUploadSpaceFileUrl", &body, &[])
    }

    /// Upload bytes using the method returned by Notion: multipart POST or raw PUT.
    /// Only upload-specific headers go to storage, never the Notion session cookies.
    pub fn upload_file(
        &self,
        signed_upload: &Value,
        file_name: &str,
        content_type: &str,
        data: Vec<u8>,
    ) -> Result<(), Error> {
        if self.is_read_only() {
            return Err(Error::ReadOnly);
        }
        let kind = signed_upload["type"].as_str();
        let post_url = signed_upload["signedUploadPostUrl"]
            .as_str()
            .filter(|s| !s.is_empty());
        let put_url = signed_upload["signedPutUrl"]
            .as_str()
            .or_else(|| signed_upload["signedUploadPutUrl"].as_str())
            .filter(|s| !s.is_empty());
        let (url, method, headers, body) = match (kind, post_url, put_url) {
            (Some("POST") | None, Some(url), _) => {
                post_upload(signed_upload, url, file_name, &data)?
            }
            (Some("PUT") | None, _, Some(url)) => {
                put_upload(signed_upload, url, content_type, data)?
            }
            _ => {
                // Useful diagnostics without exposing signed URLs, policy values or credentials.
                let keys: Vec<_> = signed_upload
                    .as_object()
                    .into_iter()
                    .flat_map(|o| o.keys())
                    .map(String::as_str)
                    .collect();
                let kind = match kind {
                    Some("POST") => "POST",
                    Some("PUT") => "PUT",
                    Some(_) => "unknown",
                    None => "missing",
                };
                return Err(Error::BadResponse(format!(
                    "unsupported upload response (type: {kind}, fields: {})",
                    keys.join(", ")
                )));
            }
        };
        let response = self.raw_request(url, method, headers, Some(body))?;
        match response.status {
            200..=299 => Ok(()),
            status => Err(Error::Http {
                status,
                body: response.text(),
            }),
        }
    }

    // ------------------------------------------------------------------
    // Bookmarks (capture I-bookmark.json)
    // ------------------------------------------------------------------

    /// POST setBookmarkMetadata: the server fetches title/description/icon
    /// for the URL and writes them into the block. Write endpoint: blocked by
    /// the read-only kill switch.
    pub fn set_bookmark_metadata(
        &self,
        block_id: &str,
        space_id: &str,
        url: &str,
    ) -> Result<Value, Error> {
        let body = set_bookmark_metadata_body(block_id, space_id, url);
        self.post_json("setBookmarkMetadata", &body, &[])
    }

    // ------------------------------------------------------------------
    // Transactions (capture 02-type-hello.json, C-inline-database.json)
    // ------------------------------------------------------------------

    fn post_transactions(&self, endpoint: &str, body: &Value) -> Result<Value, Error> {
        let transactions = body["transactions"]
            .as_array()
            .ok_or_else(|| Error::BadResponse("missing transactions".into()))?;
        let Some(first) = transactions.first() else {
            return self.post_json(endpoint, body, &[]);
        };
        let space = first["spaceId"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| Error::BadResponse("transaction missing spaceId".into()))?;
        if transactions
            .iter()
            .any(|tx| tx["spaceId"].as_str() != Some(space))
        {
            return Err(Error::BadResponse(
                "transactions span multiple spaces".into(),
            ));
        }
        self.post_json(endpoint, body, &[("x-notion-space-id", space.to_owned())])
    }

    /// POST saveTransactionsFanout: the primary write endpoint for space
    /// records. Response is {} -- there is no version echo; the caller
    /// refreshes via syncRecordValues afterwards.
    ///
    /// 'body' must already be a full envelope
    /// {"requestId", "transactions"} -- see bodies::transactions_envelope.
    pub fn save_transactions_fanout(&self, body: Value) -> Result<Value, Error> {
        self.post_transactions("saveTransactionsFanout", &body)
    }

    /// POST saveTransactionsMain: the second write endpoint for user-scoped
    /// records (e.g. user_settings, collection ops with setParent).
    pub fn save_transactions_main(&self, body: Value) -> Result<Value, Error> {
        self.post_transactions("saveTransactionsMain", &body)
    }
}

/// Storage headers may be a JSON object, pairs, or named header entries.
fn upload_headers(value: &Value) -> Result<Vec<(String, String)>, Error> {
    let bad = || Error::BadResponse("invalid upload headers".into());
    match value {
        Value::Null => Ok(Vec::new()),
        Value::Object(headers) => headers
            .iter()
            .map(|(k, v)| Ok((k.clone(), v.as_str().ok_or_else(bad)?.to_owned())))
            .collect(),
        Value::Array(headers) => headers
            .iter()
            .map(|header| {
                let pair = if header.is_array() {
                    (header[0].as_str(), header[1].as_str())
                } else {
                    (
                        header["name"].as_str().or_else(|| header["key"].as_str()),
                        header["value"].as_str(),
                    )
                };
                Ok((
                    pair.0.ok_or_else(bad)?.to_owned(),
                    pair.1.ok_or_else(bad)?.to_owned(),
                ))
            })
            .collect(),
        _ => Err(bad()),
    }
}

type UploadRequest<'a> = (&'a str, Method, Vec<(String, String)>, Vec<u8>);

fn post_upload<'a>(
    signed: &Value,
    url: &'a str,
    file_name: &str,
    data: &[u8],
) -> Result<UploadRequest<'a>, Error> {
    let fields = signed["fields"]
        .as_object()
        .ok_or_else(|| Error::BadResponse("upload response missing fields".into()))?;
    let fields: Vec<_> = fields
        .iter()
        .map(|(k, v)| {
            v.as_str()
                .map(|v| (k.clone(), v.to_owned()))
                .ok_or_else(|| Error::BadResponse("invalid upload form field".into()))
        })
        .collect::<Result<_, _>>()?;
    let boundary = format!("----rotion-{}", uuid::Uuid::new_v4().simple());
    let body = encode_multipart_form_data(&fields, "file", file_name, data, &boundary);
    let mut headers = upload_headers(&signed["postHeaders"])?;
    headers.retain(|(k, _)| !k.eq_ignore_ascii_case("content-type"));
    headers.push((
        "content-type".into(),
        format!("multipart/form-data; boundary={boundary}"),
    ));
    Ok((url, Method::Post, headers, body))
}

fn put_upload<'a>(
    signed: &Value,
    url: &'a str,
    content_type: &str,
    data: Vec<u8>,
) -> Result<UploadRequest<'a>, Error> {
    let mut headers = upload_headers(&signed["putHeaders"])?;
    if !headers
        .iter()
        .any(|(k, _)| k.eq_ignore_ascii_case("content-type"))
    {
        headers.push(("content-type".into(), content_type.to_owned()));
    }
    Ok((url, Method::Put, headers, data))
}
