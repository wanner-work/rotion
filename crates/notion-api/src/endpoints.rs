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
    /// {"recordMap": {...}} answer.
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
        loop {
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
                            Some(next) => {
                                cursor = next.clone();
                                chunks += 1;
                                continue;
                            }
                            None => break,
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
                if stack.is_empty() {
                    return Ok(json!({"recordMap": merged}));
                }
                cursor = response["cursor"].clone();
                chunk_number += 1;
            }
            break;
        }
        Ok(json!({"recordMap": merged}))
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

    /// POST getUploadSpaceFileUrl: S3 presigned POST data for an upload.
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

    /// Uploads the file bytes to S3 with the presigned POST data returned by
    /// get_upload_space_file_url (capture D-upload.json: multipart/form-data,
    /// all 'fields' first, the file part last, response 204).
    ///
    /// Sends only the multipart content-type header to S3 -- no session
    /// cookies.
    pub fn upload_file(
        &self,
        signed_upload: &Value,
        file_name: &str,
        data: Vec<u8>,
    ) -> Result<(), Error> {
        let url = signed_upload
            .get("signedUploadPostUrl")
            .and_then(|u| u.as_str())
            .ok_or_else(|| {
                Error::BadResponse("upload response missing signedUploadPostUrl".into())
            })?;
        let fields = signed_upload
            .get("fields")
            .and_then(|f| f.as_object())
            .ok_or_else(|| Error::BadResponse("upload response missing fields".into()))?;
        let form_fields: Vec<(String, String)> = fields
            .iter()
            .map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_string()))
            .collect();

        let boundary = format!("----notion-rune-{}", uuid::Uuid::new_v4().simple());
        let body = encode_multipart_form_data(&form_fields, "file", file_name, &data, &boundary);
        let headers = vec![(
            "content-type".to_string(),
            format!("multipart/form-data; boundary={boundary}"),
        )];
        let response = self.raw_request(url, Method::Post, headers, Some(body))?;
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
