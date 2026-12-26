//! The sync engine (spec 3.4/3.5): ApiWorker jobs, polling of the open
//! page, and the durable write path. The engine owns the client, the worker
//! pool and the write pump once a session exists; everything else on the UI
//! thread only submits jobs and drains channels.

pub mod apply;
pub mod pump;
pub mod write_queue;

use notion_api::bodies::SyncRecordRequest;
use notion_api::{ApiWorker, Client};
use rustc_hash::FxHashMap;
use std::sync::Arc;

pub use pump::{Pump, PumpEvent};
pub use write_queue::{Wq, WqEffect, WqEvent, WqState};

/// How often the open page is polled (spec 3.3: ~5 s).
pub const PAGE_POLL_INTERVAL: f64 = 5.0;
/// At most this many records per polled page and poll (the page and a window of its tree).
pub const PAGE_POLL_MAX_RECORDS: usize = 1000;
/// At most this many blocks of a page's tree are polled at all, window by window.
pub const PAGE_POLL_MAX_TREE: usize = 20_000;
/// A cached page opened (or the app focused) after this many seconds is reloaded in full.
pub const PAGE_REVALIDATE_SECS: f64 = 30.0;
/// The page-chunk limit per loadPageChunk request.
pub const PAGE_CHUNK_LIMIT: u32 = 100;

/// What a submitted job was for, so results can be applied.
#[derive(Clone, Debug)]
pub enum JobKind {
    /// getSpacesInitial: workspaces + space views.
    SpacesInitial,
    MissingSpace,
    SidebarRecords(Vec<(String, String)>),
    /// getSidebarSections: section order + sidebar_section records.
    SidebarSections,
    JoinedTeams(String),
    /// load_all_page_chunks: cache-first full page load.
    LoadPage(String),
    /// syncRecordValuesSpaceInitial with versions (open-page polling and
    /// rollback resyncs).
    SyncRecords(Vec<String>),
    /// search (quick find or mention menu). For a mention request the editor
    /// token to answer is carried along.
    Search { query: String, mention_req: Option<u64> },
    /// queryCollection initial load for one database view.
    QueryDb { block_id: String, view_id: String },
    /// Cache rebuild: a full reload of one page whose records replace the local ones.
    RebuildPage(String),
}

/// Networking + durable write plumbing for one signed-in session.
#[derive(Default)]
pub struct SyncEngine {
    pub client: Option<Arc<Client>>,
    worker: Option<ApiWorker>,
    pump: Option<Pump>,
    /// In-flight job ids and what they were for.
    pub jobs: FxHashMap<u64, JobKind>,
    /// App-clock time when the open page is polled next.
    pub page_poll_due: f64,
    /// Whether a page poll is in flight (one at a time).
    pub page_poll_busy: bool,
    /// Counts the timed polls; selects the window of a long page's tree to check.
    pub page_poll_round: usize,
}

impl SyncEngine {
    pub fn is_ready(&self) -> bool {
        self.client.is_some() && self.worker.is_some()
    }

    /// Wires the engine for a session. `store` is the per-user store handle.
    pub fn connect(&mut self, client: Arc<Client>, store: notion_store::StoreHandle, waker: rune::Waker) {
        self.disconnect();
        self.client = Some(client.clone());
        self.worker = Some(ApiWorker::with_waker(client.clone(), 4, waker.clone()));
        // A live snapshot (crate::live) never writes to Notion.
        self.pump = (!crate::live::active()).then(|| Pump::new(store, client, waker));
    }

    /// Tears the previous session's plumbing down off the UI thread
    /// (dropping a worker or sender joins threads that may still be
    /// finishing network calls).
    pub fn disconnect(&mut self) {
        self.client = None;
        self.jobs.clear();
        if let (Some(worker), Some(pump)) = (self.worker.take(), self.pump.take()) {
            std::thread::Builder::new()
                .name("notion-sync-teardown".into())
                .spawn(move || {
                    drop(pump);
                    drop(worker);
                })
                .ok();
        }
    }

    pub fn loading_page(&self, id: &str) -> bool {
        self.jobs.values().any(|job| matches!(job, JobKind::LoadPage(page) if page == id))
    }

    pub fn refreshing_page(&self, id: &str) -> bool {
        self.jobs.values().any(|job| match job {
            JobKind::LoadPage(page) | JobKind::RebuildPage(page) => page == id,
            JobKind::SyncRecords(ids) => ids.iter().any(|page| page == id),
            JobKind::QueryDb { block_id, .. } => block_id == id,
            _ => false,
        })
    }

    pub fn loading_sidebar_record(&self, table: &str, id: &str) -> bool {
        self.jobs.values().any(|job| matches!(job, JobKind::SidebarRecords(ids) if ids.iter().any(|(t, v)| t == table && v == id)))
    }

    pub fn pump(&self) -> Option<&Pump> {
        self.pump.as_ref()
    }

    /// Queues a job and remembers what it was for.
    pub fn submit(&mut self, kind: JobKind, job: notion_api::Job) -> Option<u64> {
        let worker = self.worker.as_ref()?;
        let id = worker.submit(job);
        self.jobs.insert(id, kind);
        Some(id)
    }

    pub fn results(&self) -> Option<&crossbeam_channel::Receiver<notion_api::WorkerResult>> {
        self.worker.as_ref().map(|worker| worker.results())
    }

    pub fn take_kind(&mut self, id: u64) -> Option<JobKind> {
        self.jobs.remove(&id)
    }

    // ------------------------------------------------------------------
    // Job builders: each closes over a cloned Arc<Client> and runs on the
    // worker pool; results come back tagged on the results channel.
    // ------------------------------------------------------------------

    pub fn submit_spaces_initial(&mut self) -> Option<u64> {
        self.client.as_ref()?;
        self.submit(JobKind::SpacesInitial, Box::new(|c| c.get_spaces_initial()))
    }

    pub fn submit_missing_space(&mut self, space_id: String, view_id: String) -> Option<u64> {
        let requests = vec![SyncRecordRequest::new("space", &space_id, Some(space_id.clone()), -1), SyncRecordRequest::new("space_view", &view_id, Some(space_id.clone()), -1)];
        self.submit(JobKind::MissingSpace, Box::new(move |c| c.sync_record_values_for_space(&space_id, &requests)))
    }

    pub fn submit_sidebar_records(&mut self, space_id: String, requests: Vec<SyncRecordRequest>) -> Option<u64> {
        let ids = requests.iter().map(|r| (r.table.clone(), r.id.clone())).collect();
        self.submit(JobKind::SidebarRecords(ids), Box::new(move |c| c.sync_record_values_for_space(&space_id, &requests)))
    }

    /// Property dependencies share the record-result path; user records use Main,
    /// collection/schema records use the space endpoint, all on a worker.
    pub fn submit_property_records(&mut self, space_id: String, requests: Vec<SyncRecordRequest>) -> Option<u64> {
        let ids = requests.iter().map(|r| (r.table.clone(), r.id.clone())).collect();
        self.submit(JobKind::SidebarRecords(ids), Box::new(move |c| {
            let (users, space): (Vec<_>, Vec<_>) = requests.into_iter().partition(|r| r.table == "notion_user");
            let mut map = notion_model::RecordMap::new();
            if !space.is_empty() { map.merge_response(c.sync_record_values_for_space(&space_id, &space)?); }
            if !users.is_empty() { map.merge_response(c.sync_record_values_main(&users)?); }
            let mut records = serde_json::Map::new();
            for (table, id, record) in map.iter() {
                records.entry(table.to_owned()).or_insert_with(|| serde_json::json!({}))
                    [id] = serde_json::json!({"value": record.value, "role": record.role});
            }
            Ok(serde_json::json!({"recordMap": records}))
        }))
    }

    pub fn submit_joined_teams(&mut self, space_id: &str) {
        if self.jobs.values().any(|job| matches!(job, JobKind::JoinedTeams(id) if id == space_id)) {
            return;
        }
        let space_id = space_id.to_owned();
        self.submit(JobKind::JoinedTeams(space_id.clone()), Box::new(move |c| c.get_teams_v2(&space_id)));
    }

    pub fn submit_sidebar_sections(&mut self, space_id: &str) -> Option<u64> {
        self.client.as_ref()?;
        let space_id = space_id.to_owned();
        self.submit(
            JobKind::SidebarSections,
            Box::new(move |c| c.get_sidebar_sections(&space_id)),
        )
    }

    pub fn submit_load_page(&mut self, page_id: &str) -> Option<u64> {
        self.client.as_ref()?;
        if self.loading_page(page_id) { return None; }
        let page_id = page_id.to_owned();
        self.submit(
            JobKind::LoadPage(page_id.clone()),
            Box::new(move |c| c.load_all_page_chunks(&page_id, PAGE_CHUNK_LIMIT)),
        )
    }

    pub fn submit_rebuild_page(&mut self, page_id: &str) -> Option<u64> {
        self.client.as_ref()?;
        let page_id = page_id.to_owned();
        self.submit(
            JobKind::RebuildPage(page_id.clone()),
            Box::new(move |c| c.load_all_page_chunks(&page_id, PAGE_CHUNK_LIMIT)),
        )
    }

    pub fn submit_sync_records(&mut self, requests: Vec<SyncRecordRequest>) -> Option<u64> {
        self.client.as_ref()?;
        self.submit(
            JobKind::SyncRecords(requests.iter().filter(|r| r.table == "block").map(|r| r.id.clone()).collect()),
            Box::new(move |c| c.sync_record_values_space_initial(&requests)),
        )
    }

    pub fn submit_ack_refresh(&mut self, space_id: String, requests: Vec<SyncRecordRequest>) -> Option<u64> {
        self.client.as_ref()?;
        let ids = requests.iter().filter(|r| r.table == "block").map(|r| r.id.clone()).collect();
        self.submit(JobKind::SyncRecords(ids), Box::new(move |client| client.sync_record_values_for_space(&space_id, &requests)))
    }

    pub fn submit_search(&mut self, query: &str, mention_req: Option<u64>) -> Option<u64> {
        let Some(client) = self.client.as_ref() else { return None };
        let space_id = client.space_id().unwrap_or_default();
        let query = query.to_owned();
        self.submit(
            JobKind::Search { query: query.clone(), mention_req },
            Box::new(move |c| {
                match mention_req {
                    Some(_) => c.search_mention_menu(&query, &space_id, &[], &[], &[]),
                    None => c.search_quick_find(&query, &space_id, &[], &[]),
                }
            }),
        )
    }

    /// Query one database view. With `more` (the view's compiled request and a
    /// row limit) it re-sends that request with the larger limit ("Load more"),
    /// otherwise it runs the initial load with the view's own limit.
    pub fn submit_query_db(&mut self, block_id: &str, view_id: &str, more: Option<(serde_json::Value, u32)>) -> Option<u64> {
        self.client.as_ref()?;
        let block_id = block_id.to_owned();
        let view_id = view_id.to_owned();
        self.submit(
            JobKind::QueryDb { block_id: block_id.clone(), view_id: view_id.clone() },
            Box::new(move |c| match more {
                Some((compiled, limit)) => c.query_collection_more(&compiled, limit),
                None => {
                    let space_id = c.space_id().unwrap_or_default();
                    c.query_collection_initial_load(&view_id, &block_id, &space_id, "Europe/Zurich")
                }
            }),
        )
    }
}

#[cfg(test)]
mod job_tests {
    use super::*;
    #[test]
    fn loading_indicators_follow_matching_jobs() {
        let mut sync = SyncEngine::default();
        sync.jobs.insert(1, JobKind::LoadPage("a".into()));
        sync.jobs.insert(2, JobKind::SyncRecords(vec!["b".into()]));
        sync.jobs.insert(3, JobKind::SidebarRecords(vec![("team".into(), "t".into())]));
        assert!(sync.loading_page("a"));
        assert!(!sync.loading_page("b"));
        assert!(sync.refreshing_page("b"));
        assert!(sync.loading_sidebar_record("team", "t"));
        sync.take_kind(1);
        sync.take_kind(2);
        sync.take_kind(3);
        assert!(!sync.refreshing_page("a"));
        assert!(!sync.refreshing_page("b"));
        assert!(!sync.loading_sidebar_record("team", "t"));
    }
}
