//! Request body builders.
//!
//! Every body below is transcribed from the captures in
//! fixtures/notion-capture/ (see the per-function comments for the fixture
//! file). The crate deliberately works with serde_json::Value; the record
//! model lives in notion-model, which this crate must not depend on.

use serde_json::{json, Value};

/// A single record pointer for syncRecordValues* endpoints, with the
/// version to fetch (-1 = any version / fetch everything).
#[derive(Clone, Debug)]
pub struct SyncRecordRequest {
    pub table: String,
    pub id: String,
    /// The pointer's space; None for user-scoped tables (notion_user, ...).
    pub space_id: Option<String>,
    /// -1 or the last seen version.
    pub version: i64,
}

impl SyncRecordRequest {
    pub fn new(table: impl Into<String>, id: impl Into<String>, space_id: Option<String>, version: i64) -> Self {
        SyncRecordRequest {
            table: table.into(),
            id: id.into(),
            space_id,
            version,
        }
    }
}

/// The request body for syncRecordValuesMain / syncRecordValuesSpaceInitial
/// (capture A-page-load.json):
/// {"requests":[{"pointer":{"table":"block","id":"...","spaceId":"..."},
///               "version":-1}],
///  "spacePointer":{"table":"space","id":"<active space>"}}
pub fn sync_record_values_body(
    requests: &[SyncRecordRequest],
    space_pointer_id: &str,
) -> Value {
    let requests: Vec<Value> = requests
        .iter()
        .map(|r| {
            let mut pointer = json!({"table": r.table, "id": r.id});
            if let Some(space_id) = &r.space_id {
                pointer["spaceId"] = json!(space_id);
            }
            json!({"pointer": pointer, "version": r.version})
        })
        .collect();
    json!({
        "requests": requests,
        "spacePointer": {"table": "space", "id": space_pointer_id}
    })
}

/// Body of loadCachedPageChunkV2 (capture A-page-load.json "direct").
pub fn load_cached_page_chunk_v2_body(page_id: &str, cursor: &Value) -> Value {
    json!({
        "page": {"id": page_id},
        "cursor": cursor,
        "verticalColumns": false
    })
}

/// Body of loadPageChunk (capture A-page-load.json "direct").
pub fn load_page_chunk_body(page_id: &str, limit: u32, cursor: &Value, chunk_number: u32) -> Value {
    json!({
        "pageId": page_id,
        "limit": limit,
        "cursor": cursor,
        "chunkNumber": chunk_number,
        "verticalColumns": false
    })
}

/// Body of getSidebarSections (capture B-sidebar.json).
pub fn get_sidebar_sections_body(space_id: &str) -> Value {
    json!({"spaceId": space_id})
}

/// Body of getTeamsV2 (capture B-sidebar.json: teamTypes ["Joined"],
/// membership summary, target = the active user).
pub fn get_teams_v2_body(space_id: &str, target_user_id: &str) -> Value {
    json!({
        "spaceId": space_id,
        "teamTypes": ["Joined"],
        "includeMembershipSummary": true,
        "targetUserId": target_user_id
    })
}

/// One page visited recently, used to boost search results.
#[derive(Clone, Copy, Debug)]
pub struct RecentPage {
    pub page_id: &'static str,
    pub visited_at: i64,
}

fn recent_pages_for_boosting(pages: &[RecentPage]) -> Value {
    pages
        .iter()
        .map(|p| json!({"visitedAt": p.visited_at, "pageId": p.page_id}))
        .collect()
}

/// The quick_find search body, exactly like capture G-search.json
/// "searchRequest" (Cmd+P Quick Find).
pub fn search_quick_find_body(
    query: &str,
    space_id: &str,
    excluded_block_ids: &[&str],
    recent_pages: &[RecentPage],
    search_session_id: &str,
    search_session_flow_number: u64,
) -> Value {
    json!({
        "type": "BlocksInSpace",
        "query": query,
        "limit": 20,
        "source": "quick_find",
        "filters": {
            "isDeletedOnly": false,
            "excludeTemplates": false,
            "navigableBlockContentOnly": false,
            "requireEditPermissions": false,
            "includePublicPagesWithoutExplicitAccess": false,
            "ancestors": [],
            "createdBy": [],
            "editedBy": [],
            "lastEditedTime": {},
            "createdTime": {},
            "inTeams": [],
            "excludeSurrogateCollections": false,
            "excludedParentCollectionIds": []
        },
        "sort": {"field": "relevance"},
        "peopleBlocksToInclude": "all",
        "spaceId": space_id,
        "excludedBlockIds": excluded_block_ids,
        "searchSessionFlowNumber": search_session_flow_number,
        "searchSessionId": search_session_id,
        "recentPagesForBoosting": recent_pages_for_boosting(recent_pages)
    })
}

/// The mention_menu search body (capture 18a-mention.json: source
/// "mention_menu", peopleBlocksToInclude "collection_view_page").
pub fn search_mention_menu_body(
    query: &str,
    space_id: &str,
    excluded_block_ids: &[&str],
    recently_mentioned_page_ids: &[&str],
    recent_pages: &[RecentPage],
    search_session_id: &str,
    search_session_flow_number: u64,
) -> Value {
    json!({
        "type": "BlocksInSpace",
        "source": "mention_menu",
        "query": query,
        "limit": 20,
        "filters": {
            "isDeletedOnly": false,
            "excludeTemplates": false,
            "navigableBlockContentOnly": false,
            "requireEditPermissions": false,
            "includePublicPagesWithoutExplicitAccess": false,
            "ancestors": [],
            "createdBy": [],
            "editedBy": [],
            "lastEditedTime": {},
            "createdTime": {},
            "inTeams": [],
            "excludeSurrogateCollections": false,
            "excludedParentCollectionIds": []
        },
        "peopleBlocksToInclude": "collection_view_page",
        "spaceId": space_id,
        "excludedBlockIds": excluded_block_ids,
        "sort": {"field": "relevance"},
        "recentlyMentionedPageIds": recently_mentioned_page_ids,
        "searchSessionFlowNumber": search_session_flow_number,
        "searchSessionId": search_session_id,
        "recentPagesForBoosting": recent_pages_for_boosting(recent_pages)
    })
}

/// The queryCollection ?src=initial_load body (capture C-inline-database.json
/// "viewLoad"): only the view pointers and client metadata; filter/sort come
/// from the stored view (collection_view.query2) on the server.
pub fn query_collection_initial_load_body(
    collection_view_id: &str,
    collection_view_block_id: &str,
    space_id: &str,
    user_time_zone: &str,
) -> Value {
    json!({
        "collectionView": {"id": collection_view_id, "spaceId": space_id},
        "collectionViewBlock": {"id": collection_view_block_id, "spaceId": space_id},
        "clientType": "notion_app",
        "supportsResultPagination": true,
        "userTimeZone": user_time_zone,
        "isFullScreen": false,
        "isMobile": false
    })
}

/// The legacy queryCollection loader body (capture C-inline-database.json
/// "notes.explicitLoader"): explicit reducer limit, sort and search query.
pub fn query_collection_legacy_body(
    collection_id: &str,
    collection_view_id: &str,
    space_id: &str,
    sort: Option<&Value>,
    search_query: &str,
    limit: u32,
    user_time_zone: &str,
) -> Value {
    let mut body = json!({
        "collection": {"id": collection_id, "spaceId": space_id},
        "collectionView": {"id": collection_view_id, "spaceId": space_id},
        "loader": {
            "type": "reducer",
            "reducers": {"collection_group_results": {"type": "results", "limit": limit}}
        },
        "searchQuery": search_query,
        "userTimeZone": user_time_zone
    });
    if let Some(sort) = sort {
        body["sort"] = sort.clone();
    }
    body
}

/// A "Load more" queryCollection body: the server's own compiled request for
/// the view (the initial load's `compiledRequest`: source, collectionView and
/// loader with the view's sort, filter and search) with a larger reducer limit.
/// Re-sending the compiled request keeps sort and filter exactly the server's.
///
/// Views name their reducer by type (`collection_group_results`, `calendar_results`,
/// `timeline_results`, `feed_results`, ...): the limit goes on the view's results
/// reducer and everything else (filters, covers) stays. Grouped views (board columns,
/// table groups, charts) keep their own per-group limits. A limit of 0 re-sends the
/// request unchanged (a view query adjusted by the client, e.g. another calendar month).
pub fn query_collection_more_body(compiled_request: &Value, limit: u32) -> Value {
    let mut body = compiled_request.clone();
    if limit == 0 {
        return body;
    }
    let reducers = &mut body["loader"]["reducers"];
    let key = reducers
        .as_object()
        .and_then(|map| {
            map.iter()
                .find(|(_, reducer)| reducer["type"] == "results")
                .map(|(key, _)| key.clone())
        })
        .unwrap_or_else(|| "collection_group_results".to_owned());
    let reducer = &mut reducers[key.as_str()];
    if !reducer.is_object() {
        *reducer = json!({"type": "results"});
    }
    reducer["limit"] = json!(limit);
    body
}

/// One url entry for getSignedFileUrls: the file url plus the block whose
/// permissions decide whether the signature is granted.
/// NOTE: no capture of this endpoint exists in fixtures/notion-capture; the
/// shape follows the web client's long-standing internal API.
pub fn signed_file_url_request(url: &str, table: &str, id: &str, space_id: &str) -> Value {
    json!({
        "url": url,
        "permissionRecord": {"table": table, "id": id, "spaceId": space_id}
    })
}

/// Body of getSignedFileUrls.
pub fn get_signed_file_urls_body(urls: &[Value]) -> Value {
    json!({"urls": urls})
}

/// Body of getUploadSpaceFileUrl (capture D-upload.json "notes.endpoint"):
/// bucket "secure", the target block record, length and space.
pub fn get_upload_space_file_url_body(
    name: &str,
    content_type: &str,
    content_length: u64,
    record_table: &str,
    record_id: &str,
    space_id: &str,
) -> Value {
    json!({
        "bucket": "secure",
        "name": name,
        "contentType": content_type,
        "record": {"table": record_table, "id": record_id, "spaceId": space_id},
        "supportExtraHeaders": true,
        "contentLength": content_length,
        "spaceId": space_id
    })
}

/// Body of setBookmarkMetadata (capture I-bookmark.json
/// "setBookmarkMetadata.req").
pub fn set_bookmark_metadata_body(block_id: &str, space_id: &str, url: &str) -> Value {
    json!({
        "type": "external-bookmark",
        "block": {"id": block_id, "spaceId": space_id},
        "url": url
    })
}

/// The saveTransactions* envelope (capture 02-type-hello.json etc.):
/// {"requestId": uuid, "transactions": [...]}.
///
/// Transactions themselves are Values because their ops belong to
/// notion-model.
pub fn transactions_envelope(transactions: Vec<Value>) -> Value {
    json!({
        "requestId": uuid::Uuid::new_v4().to_string(),
        "transactions": transactions
    })
}

/// Merges a secondary recordMap (e.g. from a fanout response) into a
/// combined recordMap without overwriting records already present.
pub fn merge_record_map(target: &mut Value, extra: &Value) {
    if !target.is_object() {
        *target = json!({});
    }
    let Some(extra_map) = extra.as_object() else { return };
    for (table, records) in extra_map {
        if table == "__version__" {
            continue;
        }
        let records = match records.as_object() {
            Some(r) => r,
            None => continue,
        };
        let target_obj = target.as_object_mut().unwrap();
        let entry = target_obj
            .entry(table.clone())
            .or_insert_with(|| json!({}));
        if !entry.is_object() {
            *entry = json!({});
        }
        let entry_obj = entry.as_object_mut().unwrap();
        for (id, record) in records {
            entry_obj.entry(id.clone()).or_insert_with(|| record.clone());
        }
    }
}
