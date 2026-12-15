//! Body shapes vs the captures in fixtures/notion-capture/.
//!
//! The expected values are inlined from the fixture files with the
//! redaction placeholders resolved to the concrete values the web client
//! sends (booleans visible in 18a-mention.json, ids substituted). Each test
//! cites its fixture.

use serde_json::{json, Value};

use super::bodies::*;

fn v(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}

#[test]
fn sync_record_values_body_matches_a_page_load_fixture() {
    // A-page-load.json, syncRecordValuesSpaceInitial:
    // requests: [prompt, block, space_user], spacePointer = active space.
    let body = sync_record_values_body(
        &[
            SyncRecordRequest::new("prompt", "29ddc963-29a6-4ac2-b910-57e7d7e89149", Some("space-1".into()), -1),
            SyncRecordRequest::new("block", "page-1", Some("space-1".into()), -1),
            SyncRecordRequest::new("space_user", "user-1|space-1", Some("space-1".into()), 6),
        ],
        "space-1",
    );
    let expected = v(
        r#"{"requests":[
             {"pointer":{"table":"prompt","id":"29ddc963-29a6-4ac2-b910-57e7d7e89149","spaceId":"space-1"},"version":-1},
             {"pointer":{"table":"block","id":"page-1","spaceId":"space-1"},"version":-1},
             {"pointer":{"id":"user-1|space-1","table":"space_user","spaceId":"space-1"},"version":6}],
           "spacePointer":{"table":"space","id":"space-1"}}"#,
    );
    assert_eq!(body, expected);

    // syncRecordValuesMain keeps the same envelope but omits spaceId on
    // user-scoped pointers (A-page-load.json).
    let body = sync_record_values_body(
        &[SyncRecordRequest::new("notion_user", "user-1", None, -1)],
        "space-1",
    );
    assert_eq!(
        body["requests"][0],
        v(r#"{"pointer":{"table":"notion_user","id":"user-1"},"version":-1}"#)
    );
}

#[test]
fn page_chunk_bodies_match_a_page_load_fixture() {
    // loadCachedPageChunkV2: {"page":{"id":...},"cursor":{"stack":[]},
    // "verticalColumns":false}
    assert_eq!(
        load_cached_page_chunk_v2_body("page-1", &json!({"stack": []})),
        v(r#"{"page":{"id":"page-1"},"cursor":{"stack":[]},"verticalColumns":false}"#)
    );
    // loadPageChunk: {"pageId":...,"limit":100,"cursor":{"stack":[]},
    // "chunkNumber":0,"verticalColumns":false}
    assert_eq!(
        load_page_chunk_body("page-1", 100, &json!({"stack": []}), 0),
        v(r#"{"pageId":"page-1","limit":100,"cursor":{"stack":[]},"chunkNumber":0,"verticalColumns":false}"#)
    );
}

#[test]
fn sidebar_bodies_match_b_sidebar_fixture() {
    assert_eq!(
        get_sidebar_sections_body("space-1"),
        v(r#"{"spaceId":"space-1"}"#)
    );
    // getTeamsV2: {"spaceId":...,"teamTypes":["Joined"],
    // "includeMembershipSummary":true,"targetUserId":<user>}
    assert_eq!(
        get_teams_v2_body("space-1", "user-1"),
        v(r#"{"spaceId":"space-1","teamTypes":["Joined"],"includeMembershipSummary":true,"targetUserId":"user-1"}"#)
    );
}

#[test]
fn quick_find_body_matches_g_search_fixture() {
    // G-search.json "searchRequest", with the <R> booleans resolved to the
    // concrete values visible in 18a-mention.json.
    let body = search_quick_find_body(
        "Lab",
        "space-1",
        &["page-1", "428fd86d-e1ea-8012-9837-cd5dc9da7f3e"],
        &[
            RecentPage { page_id: "page-1", visited_at: 1796036082716 },
            RecentPage { page_id: "428fd86d-e1ea-80dd-912c-f75a752c9394", visited_at: 1796035020000 },
        ],
        "session-1",
        2,
    );
    let expected = v(
        r#"{"type":"BlocksInSpace","query":"Lab","limit":20,"source":"quick_find",
            "filters":{
              "isDeletedOnly":false,"excludeTemplates":false,
              "navigableBlockContentOnly":false,"requireEditPermissions":false,
              "includePublicPagesWithoutExplicitAccess":false,
              "ancestors":[],"createdBy":[],"editedBy":[],
              "lastEditedTime":{},"createdTime":{},"inTeams":[],
              "excludeSurrogateCollections":false,
              "excludedParentCollectionIds":[]},
            "sort":{"field":"relevance"},
            "peopleBlocksToInclude":"all",
            "spaceId":"space-1",
            "excludedBlockIds":["page-1","428fd86d-e1ea-8012-9837-cd5dc9da7f3e"],
            "searchSessionFlowNumber":2,
            "searchSessionId":"session-1",
            "recentPagesForBoosting":[
              {"visitedAt":1796036082716,"pageId":"page-1"},
              {"visitedAt":1796035020000,"pageId":"428fd86d-e1ea-80dd-912c-f75a752c9394"}]}"#,
    );
    assert_eq!(body, expected);
}

#[test]
fn mention_menu_body_matches_18a_fixture() {
    // 18a-mention.json http[6].body (concrete booleans from the capture).
    let body = search_mention_menu_body(
        "Notion Rune L",
        "space-1",
        &["page-1"],
        &[],
        &[RecentPage { page_id: "page-1", visited_at: 1796034458152 }],
        "session-1",
        1,
    );
    assert_eq!(body["type"], json!("BlocksInSpace"));
    assert_eq!(body["source"], json!("mention_menu"));
    assert_eq!(body["limit"], json!(20));
    assert_eq!(body["peopleBlocksToInclude"], json!("collection_view_page"));
    assert_eq!(body["filters"]["excludedParentCollectionIds"], json!([]));
    assert_eq!(body["recentlyMentionedPageIds"], json!([]));
    assert_eq!(body["spaceId"], json!("space-1"));
    assert_eq!(body["excludedBlockIds"], json!(["page-1"]));
    assert_eq!(body["sort"], json!({"field": "relevance"}));
    assert_eq!(
        body["recentPagesForBoosting"],
        json!([{"visitedAt": 1796034458152i64, "pageId": "page-1"}])
    );
    // Filter block identical to the quick_find variant.
    assert!(body["filters"].is_object());
}

#[test]
fn query_collection_initial_load_matches_c_fixture() {
    // C-inline-database.json viewLoad[1].req. URL gets ?src=initial_load,
    // body has no loader/sort.
    let body = query_collection_initial_load_body(
        "428fd86d-e1ea-8080-a937-000c2dd45f3a",
        "428fd86d-e1ea-807c-a151-c377789d49e7",
        "space-1",
        "Europe/Zurich",
    );
    let expected = v(
        r#"{"collectionView":{"id":"428fd86d-e1ea-8080-a937-000c2dd45f3a","spaceId":"space-1"},
            "collectionViewBlock":{"id":"428fd86d-e1ea-807c-a151-c377789d49e7","spaceId":"space-1"},
            "clientType":"notion_app","supportsResultPagination":true,
            "userTimeZone":"Europe/Zurich","isFullScreen":false,"isMobile":false}"#,
    );
    assert_eq!(body, expected);
}

#[test]
fn query_collection_legacy_matches_c_fixture() {
    // C-inline-database.json notes.explicitLoader: collection key variant
    // with reducer limit 50 and an explicit sort.
    let sort = v(r#"[{"property":"title","direction":"descending"}]"#);
    let body = query_collection_legacy_body(
        "collection-1",
        "view-1",
        "space-1",
        Some(&sort),
        "",
        50,
        "Europe/Zurich",
    );
    assert_eq!(
        body["collection"],
        v(r#"{"id":"collection-1","spaceId":"space-1"}"#)
    );
    assert_eq!(
        body["loader"],
        v(r#"{"type":"reducer","reducers":{"collection_group_results":{"type":"results","limit":50}}}"#)
    );
    assert_eq!(body["sort"], sort);
    assert_eq!(body["searchQuery"], json!(""));
    assert_eq!(body["userTimeZone"], json!("Europe/Zurich"));
    // Without a sort the key is absent (server applies collection_view.query2).
    let body = query_collection_legacy_body("collection-1", "view-1", "space-1", None, "", 50, "Europe/Zurich");
    assert!(body.get("sort").is_none());
}

#[test]
fn query_collection_more_keeps_the_compiled_view_query() {
    // L5-db-sorted-insert.json: the initial load's compiledRequest.
    let compiled = json!({
        "collectionView": {"id": "view-1", "spaceId": "space-1"},
        "source": {"type": "collection", "id": "collection-1", "spaceId": "space-1"},
        "loader": {"userId": "user-1", "userTimeZone": "Europe/Zurich", "archiveStatus": "NON_ARCHIVED", "searchQuery": "",
            "sort": [{"property": "Q<]s", "direction": "descending"}],
            "filter": {"operator": "and", "filters": []},
            "reducers": {"collection_group_results": {"type": "results", "limit": 50}}},
        "clientType": "notion_app"
    });
    let body = query_collection_more_body(&compiled, 100);
    assert_eq!(body["loader"]["reducers"]["collection_group_results"], json!({"type": "results", "limit": 100}));
    assert_eq!(body["loader"]["sort"], compiled["loader"]["sort"]);
    assert_eq!(body["loader"]["filter"], compiled["loader"]["filter"]);
    assert_eq!(body["source"], compiled["source"]);
    assert_eq!(body["collectionView"], compiled["collectionView"]);
}

#[test]
fn query_collection_more_sets_the_limit_on_the_views_own_reducer() {
    let compiled = json!({"loader": {"reducers": {"calendar_results": {"type": "results", "limit": 50,
        "filter": {"operator": "and", "filters": [{"property": "d"}]}}}}});
    let body = query_collection_more_body(&compiled, 100);
    assert_eq!(body["loader"]["reducers"]["calendar_results"]["limit"], json!(100));
    assert_eq!(body["loader"]["reducers"]["calendar_results"]["filter"], compiled["loader"]["reducers"]["calendar_results"]["filter"]);
    assert!(body["loader"]["reducers"].get("collection_group_results").is_none());
    // Covers and other reducer options survive.
    let gallery = json!({"loader": {"reducers": {"collection_group_results": {"type": "results", "limit": 50, "loadContentCover": true}}}});
    assert_eq!(query_collection_more_body(&gallery, 75)["loader"]["reducers"]["collection_group_results"],
        json!({"type": "results", "limit": 75, "loadContentCover": true}));
    // 0 re-sends the request as it is.
    assert_eq!(query_collection_more_body(&compiled, 0), compiled);
}

#[test]
fn upload_body_matches_d_fixture() {
    // D-upload.json notes.endpoint: bucket secure, block record, length.
    let body = get_upload_space_file_url_body(
        "rune-lab-test.png",
        "image/png",
        131,
        "block",
        "428fd86d-e1ea-80b7-b962-dd65149991bb",
        "space-1",
    );
    let expected = v(
        r#"{"bucket":"secure","name":"rune-lab-test.png","contentType":"image/png",
            "record":{"table":"block","id":"428fd86d-e1ea-80b7-b962-dd65149991bb","spaceId":"space-1"},
            "supportExtraHeaders":true,"contentLength":131,"spaceId":"space-1"}"#,
    );
    assert_eq!(body, expected);
}

#[test]
fn bookmark_body_matches_i_fixture() {
    // I-bookmark.json setBookmarkMetadata.req.
    let body = set_bookmark_metadata_body(
        "428fd86d-e1ea-80de-96ef-e092f9253582",
        "space-1",
        "https://example.com/",
    );
    let expected = v(
        r#"{"type":"external-bookmark",
            "block":{"id":"428fd86d-e1ea-80de-96ef-e092f9253582","spaceId":"space-1"},
            "url":"https://example.com/"}"#,
    );
    assert_eq!(body, expected);
}

#[test]
fn transaction_envelope_shape() {
    // 02-type-hello.json: {"requestId": uuid, "transactions": [...]}.
    let envelope = transactions_envelope(vec![json!({"id": "t-1"}), json!({"id": "t-2"})]);
    assert!(envelope["requestId"].as_str().unwrap().len() == 36);
    assert_eq!(
        envelope["transactions"],
        json!([{"id": "t-1"}, {"id": "t-2"}])
    );
}

#[test]
fn signed_file_urls_body_shape() {
    let body = get_signed_file_urls_body(&[
        signed_file_url_request("https://prod-files-secure.s3.amazonaws.com/x", "block", "b-1", "space-1"),
    ]);
    assert_eq!(
        body,
        v(r#"{"urls":[{"url":"https://prod-files-secure.s3.amazonaws.com/x",
              "permissionRecord":{"table":"block","id":"b-1","spaceId":"space-1"}}]}"#)
    );
}

#[test]
fn merge_record_map_merges_without_overwriting() {
    let mut target = v(
        r#"{"__version__":3,"block":{"b-1":{"role":"editor"}}}"#,
    );
    let extra = v(
        r#"{"__version__":3,"block":{"b-2":{"role":"editor"},"b-1":{"role":"reader"}},
            "team":{"t-1":{"role":"editor"}}}"#,
    );
    merge_record_map(&mut target, &extra);
    assert!(target["block"]["b-1"].is_object());
    assert_eq!(target["block"]["b-1"].as_object().unwrap().len(), 1);
    assert_eq!(target["block"]["b-1"]["role"], json!("editor"));
    assert!(target["block"]["b-2"].is_object());
    assert!(target["team"]["t-1"].is_object());
}
