//! Endpoint tests against the fake transport: URLs, fanout following,
//! page-chunk fallback, upload multipart.

use std::sync::Arc;

use serde_json::json;

use super::bodies::{SyncRecordRequest, RecentPage};
use super::endpoints::LegacyQuery;
use super::client::Client;
use super::error::Error;
use super::session::Session;
use super::transport::{fake, HttpRequest, HttpResponse, Method, Transport};

struct Shim(Arc<fake::FakeTransport>);
impl Transport for Shim {
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, Error> {
        self.0.send(request)
    }
}

fn client() -> (Client, Arc<fake::FakeTransport>) {
    let t = Arc::new(fake::FakeTransport::new());
    let c = Client::with_transport(
        Session::new("tok", "user-1"),
        "23.13.20261130.0654",
        Box::new(Shim(t.clone())),
    );
    c.set_space_id(Some("space-1".into()));
    (c, t)
}

#[test]
fn simple_endpoints_use_right_paths_and_bodies() {
    let (c, t) = client();
    t.push_json(200, json!({}));
    c.get_spaces_initial().unwrap();
    assert_eq!(fake::url_of("getSpacesInitial"), t.seen_at(0).url);

    t.push_json(200, json!({}));
    c.get_sidebar_sections("space-1").unwrap();
    assert_eq!(fake::url_of("getSidebarSections"), t.seen_at(1).url);
    assert_eq!(fake::body_of(&t.seen_at(1))["spaceId"], json!("space-1"));

    t.push_json(200, json!({}));
    c.load_user_content().unwrap();
    assert_eq!(fake::url_of("loadUserContent"), t.seen_at(2).url);

    t.push_json(200, json!({"teams": []}));
    c.get_teams_v2("space-1").unwrap();
    assert_eq!(fake::url_of("getTeamsV2"), t.seen_at(3).url);
    let body = fake::body_of(&t.seen_at(3));
    assert_eq!(body["targetUserId"], json!("user-1"));
    assert_eq!(body["teamTypes"], json!(["Joined"]));
}

#[test]
fn sync_record_values_follows_fanout_with_cell_header() {
    // First response is empty but carries fanoutData (SUMMARY2 section A):
    // {"recordMap":{"__version__":3},
    //  "fanoutData":[{"headers":{"x-notion-cell":"prod-space-usw2-0001"},
    //                "request":{"requests":[...],"depth":1}}]}
    let (c, t) = client();
    let fanout_request = json!({
        "requests": [
            {"pointer": {"table": "block", "id": "b-9", "spaceId": "space-1"}, "version": -1}
        ],
        "depth": 1
    });
    t.push_json(
        200,
        json!({
            "recordMap": {"__version__": 3},
            "fanoutData": [
                {"headers": {"x-notion-cell": "prod-space-usw2-0001"},
                 "request": fanout_request.clone()}
            ]
        }),
    );
    t.push_json(
        200,
        json!({
            "recordMap": {
                "block": {
                    "b-9": {"spaceId": "space-1",
                            "value": {"value": {"id": "b-9", "type": "text"}, "role": "editor"}}
                }
            }
        }),
    );

    let result = c
        .sync_record_values_space_initial(&[SyncRecordRequest::new(
            "block",
            "b-9",
            Some("space-1".into()),
            -1,
        )])
        .unwrap();

    assert_eq!(t.seen().len(), 2);
    // The initial request went to syncRecordValuesSpaceInitial...
    assert_eq!(fake::url_of("syncRecordValuesSpaceInitial"), t.seen_at(0).url);
    // ...the fanout to syncRecordValuesSpaceFanout with the cell header.
    let fanout_req = t.seen_at(1);
    assert_eq!(
        fake::url_of("syncRecordValuesSpaceFanout"),
        fanout_req.url
    );
    assert_eq!(
        fake::header_of(&fanout_req, "x-notion-cell").as_deref(),
        Some("prod-space-usw2-0001")
    );
    // Fanout body is the request field, verbatim.
    assert_eq!(fake::body_of(&fanout_req), fanout_request);
    // The record from the fanout is merged in; fanoutData is gone.
    assert_eq!(result["recordMap"]["block"]["b-9"]["value"]["value"]["id"], json!("b-9"));
    assert!(result.get("fanoutData").is_none());
}

#[test]
fn sync_record_values_without_fanout_is_untouched() {
    let (c, t) = client();
    let records = json!({
        "recordMap": {
            "block": {"b-1": {"value": {"value": {"id": "b-1"}}}}
        }
    });
    t.push_json(200, records.clone());
    let result = c
        .sync_record_values_space_initial(&[SyncRecordRequest::new("block", "b-1", Some("space-1".into()), -1)])
        .unwrap();
    assert_eq!(t.seen().len(), 1);
    assert_eq!(result, records);
}

#[test]
fn sync_record_values_main_body_and_url() {
    let (c, t) = client();
    t.push_json(200, json!({"recordMap": {}}));
    c.sync_record_values_main(&[SyncRecordRequest::new("notion_user", "user-1", None, -1)])
        .unwrap();
    let req = t.seen_at(0);
    assert_eq!(fake::url_of("syncRecordValuesMain"), req.url);
    assert_eq!(
        fake::body_of(&req)["requests"][0]["pointer"],
        json!({"table": "notion_user", "id": "user-1"})
    );
    assert_eq!(
        fake::body_of(&req)["spacePointer"],
        json!({"table": "space", "id": "space-1"})
    );
}

#[test]
fn sync_without_active_space_is_an_error() {
    let (c, t) = client();
    c.set_space_id(None);
    let err = c
        .sync_record_values_main(&[SyncRecordRequest::new("notion_user", "user-1", None, -1)])
        .unwrap_err();
    assert!(matches!(err, Error::NoActiveSpace));
    // Nothing was sent.
    assert!(t.seen().is_empty());
}

#[test]
fn load_all_page_chunks_v2_single_response() {
    let (c, t) = client();
    t.push_json(
        200,
        json!({
            "cursors": [],
            "recordMap": {"block": {"b-1": {"value": {"value": {"id": "b-1"}}}}},
            "spaceId": "space-1"
        }),
    );
    let result = c.load_all_page_chunks("page-1", 50).unwrap();
    assert_eq!(t.seen().len(), 1);
    assert_eq!(fake::url_of("loadCachedPageChunkV2"), t.seen_at(0).url);
    assert_eq!(result["recordMap"]["block"]["b-1"]["value"]["value"]["id"], json!("b-1"));
}

#[test]
fn load_all_page_chunks_v2_follows_cursors() {
    let (c, t) = client();
    t.push_json(
        200,
        json!({
            "cursors": [{"stack": ["x"]}],
            "recordMap": {"block": {"b-1": {"value": {"value": {"id": "b-1"}}}}}
        }),
    );
    t.push_json(
        200,
        json!({
            "cursors": [],
            "recordMap": {"block": {"b-2": {"value": {"value": {"id": "b-2"}}}}}
        }),
    );
    let result = c.load_all_page_chunks("page-1", 50).unwrap();
    assert_eq!(t.seen().len(), 2);
    // The second request continues from the returned cursor.
    assert_eq!(fake::body_of(&t.seen_at(1))["cursor"], json!({"stack": ["x"]}));
    // Both chunks are merged.
    assert_eq!(result["recordMap"]["block"]["b-1"]["value"]["value"]["id"], json!("b-1"));
    assert_eq!(result["recordMap"]["block"]["b-2"]["value"]["value"]["id"], json!("b-2"));
}

#[test]
fn load_all_page_chunks_hard_api_error_is_surfaced() {
    // A 404 from loadCachedPageChunkV2 is an API-level signal, not a flaky
    // network: the helper surfaces it instead of silently falling back.
    let (c, t) = client();
    t.push(404, Vec::new(), "{}");
    let err = c.load_all_page_chunks("page-1", 50).unwrap_err();
    assert!(matches!(err, Error::Http { status: 404, .. }));
}

#[test]
fn load_all_page_chunks_v2_transport_error_falls_back() {
    // Network-error fallback: a transport that fails the first send.
    struct FlakyFirst(Arc<fake::FakeTransport>);
    impl Transport for FlakyFirst {
        fn send(&self, request: HttpRequest) -> Result<HttpResponse, Error> {
            if request.url.ends_with("loadCachedPageChunkV2") {
                // Fail as a transport error, like a dropped connection.
                return Err(Error::Network("connection reset".into()));
            }
            self.0.send(request)
        }
    }
    let t = Arc::new(fake::FakeTransport::new());
    let chunk_handler = |req: &HttpRequest| {
        let body = fake::body_of(req);
        let chunk = body["chunkNumber"].as_u64().unwrap_or(0);
        if chunk == 0 {
            fake::ok_json(json!({
                "cursor": {"stack": ["more"]},
                "recordMap": {"block": {"b-1": {"value": {"value": {"id": "b-1"}}}}}
            }))
        } else {
            fake::ok_json(json!({
                "cursor": {"stack": []},
                "recordMap": {"block": {"b-2": {"value": {"value": {"id": "b-2"}}}}}
            }))
        }
    };
    // One scripted response per chunk: chunk 0, then chunk 1.
    t.push_fn(chunk_handler);
    t.push_fn(chunk_handler);
    let c = Client::with_transport(
        Session::new("tok", "user-1"),
        "23.13.20261130.0654",
        Box::new(FlakyFirst(t.clone())),
    );
    let result = c.load_all_page_chunks("page-1", 50).unwrap();
    assert_eq!(t.seen().len(), 2);
    assert_eq!(fake::url_of("loadPageChunk"), t.seen_at(0).url);
    // Chunk numbers advance: 0 then 1.
    assert_eq!(fake::body_of(&t.seen_at(0))["chunkNumber"], json!(0));
    assert_eq!(fake::body_of(&t.seen_at(1))["chunkNumber"], json!(1));
    assert_eq!(result["recordMap"]["block"]["b-1"]["value"]["value"]["id"], json!("b-1"));
    assert_eq!(result["recordMap"]["block"]["b-2"]["value"]["value"]["id"], json!("b-2"));
}

#[test]
fn search_endpoints_hit_search_with_quick_find_body() {
    let (c, t) = client();
    t.push_json(200, json!({"results": []}));
    c.search_quick_find(
        "Lab",
        "space-1",
        &["page-1"],
        &[RecentPage { page_id: "page-1", visited_at: 1_000 }],
    )
    .unwrap();
    let req = t.seen_at(0);
    assert_eq!(fake::url_of("search"), req.url);
    let body = fake::body_of(&req);
    assert_eq!(body["source"], json!("quick_find"));
    assert_eq!(body["query"], json!("Lab"));
    assert_eq!(body["spaceId"], json!("space-1"));
    assert_eq!(body["excludedBlockIds"], json!(["page-1"]));
    assert!(body["searchSessionId"].as_str().unwrap().len() == 36);

    t.push_json(200, json!({"results": []}));
    c.search_mention_menu("Lab", "space-1", &["page-1"], &[], &[]).unwrap();
    let body = fake::body_of(&t.seen_at(1));
    assert_eq!(body["source"], json!("mention_menu"));
    assert_eq!(body["peopleBlocksToInclude"], json!("collection_view_page"));
}

#[test]
fn query_collection_url_has_initial_load_source() {
    let (c, t) = client();
    t.push_json(200, json!({"result": {}, "recordMap": {}}));
    c.query_collection_initial_load("view-1", "block-1", "space-1", "Europe/Zurich")
        .unwrap();
    let req = t.seen_at(0);
    assert_eq!(
        req.url,
        "https://app.notion.com/api/v3/queryCollection?src=initial_load"
    );

    t.push_json(200, json!({"result": {}, "recordMap": {}}));
    c.query_collection_legacy(LegacyQuery {
        collection_id: "collection-1",
        collection_view_id: "view-1",
        space_id: "space-1",
        sort: Some(&json!([{"property": "title", "direction": "descending"}])),
        search_query: "",
        limit: 50,
        user_time_zone: "Europe/Zurich",
    })
    .unwrap();
    let req = t.seen_at(1);
    assert_eq!(fake::url_of("queryCollection"), req.url);
    assert_eq!(
        fake::body_of(&req)["loader"]["reducers"]["collection_group_results"]["limit"],
        json!(50)
    );
}

#[test]
fn upload_posts_multipart_with_fields_then_file() {
    let (c, t) = client();
    t.push_fn(|req| {
        assert!(req.url.starts_with("https://prod-files-secure.s3."));
        assert_eq!(req.method, Method::Post);
        // No notion cookies leak to S3.
        assert!(fake::header_of(req, "cookie").is_none());
        let content_type = fake::header_of(req, "content-type").unwrap();
        assert!(content_type.starts_with("multipart/form-data; boundary="));
        let body = String::from_utf8(req.body.clone().unwrap()).unwrap();
        // Fields first, file part last.
        let policy_pos = body.find("name=\"x-amz-credential\"").unwrap();
        let key_pos = body.find("name=\"key\"").unwrap();
        let file_pos = body.rfind("name=\"file\"").unwrap();
        assert!(policy_pos < file_pos);
        assert!(key_pos < file_pos);
        assert!(body.contains("filename=\"pic.png\""));
        assert!(body.ends_with("--\r\n"));
        assert!(body.contains("PNGDATA"));
        HttpResponse {
            status: 204,
            headers: vec![],
            body: Vec::new(),
        }
    });
    let signed = json!({
        "type": "POST",
        "url": "attachment:file-1:pic.png",
        "signedUploadPostUrl": "https://prod-files-secure.s3.us-west-2.amazonaws.com/",
        "fields": {
            "key": "space-1/file-1/pic.png",
            "x-amz-credential": "AKIA...",
            "Content-Type": "image/png"
        }
    });
    c.upload_file(&signed, "pic.png", "image/png", b"PNGDATA".to_vec()).unwrap();
    assert_eq!(t.seen().len(), 1);
}

#[test]
fn save_transactions_blocked_by_kill_switch() {
    let (c, t) = client();
    c.set_read_only(true);
    let err = c
        .save_transactions_fanout(json!({"requestId": "x", "transactions": []}))
        .unwrap_err();
    assert!(matches!(err, Error::ReadOnly));
    let err = c
        .save_transactions_main(json!({"requestId": "x", "transactions": []}))
        .unwrap_err();
    assert!(matches!(err, Error::ReadOnly));
    let err = c.set_bookmark_metadata("b-1", "space-1", "https://x.ch/").unwrap_err();
    assert!(matches!(err, Error::ReadOnly));
    assert!(matches!(c.get_upload_space_file_url("a.png", "image/png", 1, "block", "b", "space-1"), Err(Error::ReadOnly)));
    assert!(matches!(c.upload_file(&json!({}), "a.png", "image/png", vec![]), Err(Error::ReadOnly)));
    assert!(t.seen().is_empty());
}

#[test]
fn bookmark_sends_i_fixture_shape() {
    let (c, t) = client();
    c.set_read_only(false);
    t.push_json(200, json!({}));
    c.set_bookmark_metadata("b-1", "space-1", "https://example.com/").unwrap();
    let req = t.seen_at(0);
    assert_eq!(fake::url_of("setBookmarkMetadata"), req.url);
    assert_eq!(
        fake::body_of(&req),
        json!({
            "type": "external-bookmark",
            "block": {"id": "b-1", "spaceId": "space-1"},
            "url": "https://example.com/"
        })
    );
}

#[test]
fn get_upload_space_file_url_posts_d_fixture_shape() {
    let (c, t) = client();
    t.push_json(200, json!({"type": "POST", "fields": {}}));
    c.get_upload_space_file_url("pic.png", "image/png", 131, "block", "b-1", "space-1")
        .unwrap();
    let req = t.seen_at(0);
    assert_eq!(fake::url_of("getUploadSpaceFileUrl"), req.url);
    assert_eq!(
        fake::body_of(&req),
        json!({
            "bucket": "secure",
            "name": "pic.png",
            "contentType": "image/png",
            "record": {"table": "block", "id": "b-1", "spaceId": "space-1"},
            "supportExtraHeaders": true,
            "contentLength": 131,
            "spaceId": "space-1"
        })
    );
}

#[test]
fn signed_file_urls_posts_urls_array() {
    let (c, t) = client();
    t.push_json(200, json!({"signedUrls": ["https://signed"]}));
    use super::bodies::signed_file_url_request;
    c.get_signed_file_urls(&[signed_file_url_request("https://x/file.png", "block", "b-1", "space-1")])
        .unwrap();
    let req = t.seen_at(0);
    assert_eq!(fake::url_of("getSignedFileUrls"), req.url);
    assert_eq!(
        fake::body_of(&req)["urls"][0]["permissionRecord"],
        json!({"table": "block", "id": "b-1", "spaceId": "space-1"})
    );
}

#[test]
fn custom_emoji_url_reads_the_record() {
    let (c, t) = client();
    t.push_json(200, json!({"recordMap": {"custom_emoji": {"e-1": {"value": {"value": {"id": "e-1", "url": "https://x/e.png"}, "role": "reader"}}}}}));
    assert_eq!(c.custom_emoji_url("space-2", "e-1").unwrap().as_deref(), Some("https://x/e.png"));
    let body = fake::body_of(&t.seen_at(0));
    assert_eq!(body["requests"][0]["pointer"], json!({"table": "custom_emoji", "id": "e-1", "spaceId": "space-2"}));
    t.push_json(200, json!({"recordMap": {}}));
    assert_eq!(c.custom_emoji_url("space-2", "e-2").unwrap(), None);
}

#[test]
fn per_space_calls_override_active_space_without_mutating_it() {
    let (c, t) = client();
    t.push_json(200, json!({"recordMap": {}, "fanoutData": [{"headers": {"x-notion-cell": "cell-2"}, "request": {"requests": []}}]}));
    t.push_json(200, json!({"recordMap": {}}));
    c.sync_record_values_for_space("space-2", &[SyncRecordRequest::new("space", "space-2", Some("space-2".into()), -1)]).unwrap();
    for request in t.seen() {
        assert_eq!(fake::header_of(&request, "x-notion-space-id").as_deref(), Some("space-2"));
        assert_eq!(request.headers.iter().filter(|(name, _)| name.eq_ignore_ascii_case("x-notion-space-id")).count(), 1);
    }
    assert_eq!(fake::body_of(&t.seen_at(0))["spacePointer"]["id"], "space-2");
    assert_eq!(c.space_id().as_deref(), Some("space-1"));
    t.push_json(200, json!({"signedUrls": ["https://signed"]}));
    c.get_signed_file_urls_for_space("space-3", &[]).unwrap();
    assert_eq!(fake::header_of(&t.seen_at(2), "x-notion-space-id").as_deref(), Some("space-3"));
    assert_eq!(c.space_id().as_deref(), Some("space-1"));
}

#[test]
fn upload_puts_raw_bytes_and_preserves_storage_headers_without_session() {
    for key in ["signedPutUrl", "signedUploadPutUrl"] {
        for headers in [
            json!({"x-amz-server-side-encryption": "AES256"}),
            json!([["x-amz-server-side-encryption", "AES256"]]),
            json!([{"name": "x-amz-server-side-encryption", "value": "AES256"}]),
        ] {
            let (c, t) = client();
            t.push_fn(|req| {
                assert_eq!(req.method, Method::Put);
                assert_eq!(req.url, "https://storage.example.com/file?signature=secret");
                assert_eq!(req.body.as_deref(), Some(b"raw image bytes".as_slice()));
                assert_eq!(
                    fake::header_of(req, "content-type").as_deref(),
                    Some("image/jpeg")
                );
                assert_eq!(
                    fake::header_of(req, "x-amz-server-side-encryption").as_deref(),
                    Some("AES256")
                );
                assert!(fake::header_of(req, "cookie").is_none());
                assert!(fake::header_of(req, "authorization").is_none());
                HttpResponse {
                    status: 200,
                    headers: vec![],
                    body: vec![],
                }
            });
            let signed = json!({"type":"PUT", (key): "https://storage.example.com/file?signature=secret", "putHeaders":headers});
            c.upload_file(
                &signed,
                "photo.jpg",
                "image/jpeg",
                b"raw image bytes".to_vec(),
            )
            .unwrap();
            assert_eq!(t.seen().len(), 1);
        }
    }
}

#[test]
fn upload_preserves_signed_content_type_and_post_headers() {
    let (c, t) = client();
    t.push_fn(|req| {
        assert_eq!(req.method, Method::Put);
        assert_eq!(
            fake::header_of(req, "Content-Type").as_deref(),
            Some("application/octet-stream")
        );
        assert_eq!(req.headers.len(), 1);
        HttpResponse {
            status: 204,
            headers: vec![],
            body: vec![],
        }
    });
    c.upload_file(&json!({"type":"PUT","signedPutUrl":"https://storage.example.com/file","putHeaders":{"Content-Type":"application/octet-stream"}}), "f", "image/png", vec![1]).unwrap();

    t.push_fn(|req| {
        assert_eq!(req.method, Method::Post);
        assert_eq!(
            fake::header_of(req, "x-amz-test").as_deref(),
            Some("required")
        );
        assert!(
            fake::header_of(req, "content-type")
                .unwrap()
                .starts_with("multipart/form-data; boundary=")
        );
        HttpResponse {
            status: 204,
            headers: vec![],
            body: vec![],
        }
    });
    c.upload_file(&json!({"type":"POST","signedUploadPostUrl":"https://storage.example.com/","fields":{},"postHeaders":[["x-amz-test","required"]]}), "f", "image/png", vec![1]).unwrap();
}

#[test]
fn malformed_upload_response_never_falls_back_to_get_or_leaks_signed_values() {
    for response in [
        json!({"type":"PUT", "signedGetUrl":"secret-download-url", "signedToken":"secret-token"}),
        json!({"type":"POST", "signedPutUrl":"secret-put-url"}),
        json!({"type":"UNKNOWN", "signedUploadPostUrl":"secret-post-url"}),
        json!({"type":"PUT", "signedPutUrl":"https://storage.example.com", "putHeaders":[["bad"]]}),
        json!({"type":"POST", "signedUploadPostUrl":"https://storage.example.com", "fields":{"bad":42}}),
    ] {
        let (c, t) = client();
        let err = c
            .upload_file(&response, "f", "image/png", vec![1])
            .unwrap_err();
        assert!(!err.to_string().contains("secret-"));
        assert!(t.seen().is_empty());
    }
}

#[test]
fn upload_put_uses_the_real_http_transport() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::time::Duration;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(stream);
        let mut first_line = String::new();
        reader.read_line(&mut first_line).unwrap();
        assert!(first_line.starts_with("PUT /upload?signature=test HTTP/1.1"));
        let mut headers = Vec::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line == "\r\n" {
                break;
            }
            assert!(!line.is_empty());
            headers.push(line.to_ascii_lowercase());
        }
        assert!(
            headers
                .iter()
                .any(|h| h.trim() == "content-type: image/png")
        );
        assert!(
            !headers
                .iter()
                .any(|h| h.starts_with("cookie:") || h.starts_with("authorization:"))
        );
        let mut bytes = [0u8; 5];
        reader.read_exact(&mut bytes).unwrap();
        assert_eq!(&bytes, b"\0\x89PNG");
        reader
            .get_mut()
            .write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .unwrap();
    });
    let c = Client::new(Session::new("must-not-be-sent", "user"), "version");
    let response =
        json!({"type":"PUT","signedPutUrl":format!("http://{address}/upload?signature=test")});
    c.upload_file(&response, "test.png", "image/png", b"\0\x89PNG".to_vec())
        .unwrap();
    server.join().unwrap();
}
