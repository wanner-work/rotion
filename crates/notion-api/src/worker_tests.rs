//! ApiWorker tests: job ids, results channel, thread pool shutdown.

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use super::ApiWorker;
use crate::client::Client;
use crate::error::Error;
use crate::session::Session;

fn worker(threads: usize) -> ApiWorker {
    let client = Arc::new(Client::new(Session::new("tok", "user-1"), "23.13.20261130.0654"));
    ApiWorker::new(client, threads)
}

#[test]
fn jobs_run_off_thread_and_report_back() {
    let w = worker(2);
    let id_ok = w.submit(Box::new(|_c| Ok(json!({"answer": 42}))));
    let id_err = w.submit(Box::new(|_c| Err(Error::BadResponse("nope".into()))));

    let mut got_ok = None;
    let mut got_err = None;
    loop {
        let r = w.results().recv_timeout(Duration::from_secs(5)).unwrap();
        match r.id {
            i if i == id_ok => got_ok = Some(r),
            i if i == id_err => got_err = Some(r),
            _ => panic!("unexpected job id"),
        }
        if got_ok.is_some() && got_err.is_some() {
            break;
        }
    }
    assert_eq!(got_ok.unwrap().result.unwrap(), json!({"answer": 42}));
    assert!(matches!(got_err.unwrap().result, Err(Error::BadResponse(_))));
}

#[test]
fn jobs_see_the_shared_client() {
    let w = worker(1);
    w.client().set_space_id(Some("space-1".into()));
    let id = w.submit(Box::new(|c| Ok(json!({"space": c.space_id()}))));
    let r = w.results().recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(r.id, id);
    assert_eq!(r.result.unwrap()["space"], json!("space-1"));
}

#[test]
fn many_jobs_across_threads_all_return() {
    let w = worker(4);
    assert_eq!(w.threads(), 4);
    let total = 100;
    let ids: Vec<u64> = (0..total)
        .map(|n| {
            w.submit(Box::new(move |_| {
                Ok(json!({"n": n}))
            }))
        })
        .collect();
    let mut seen: Vec<Option<u64>> = vec![None; total];
    for _ in 0..total {
        let r = w.results().recv_timeout(Duration::from_secs(10)).unwrap();
        let n = r.result.as_ref().unwrap()["n"].as_u64().unwrap() as usize;
        assert_eq!(ids[n], r.id, "id mismatch for job n={n}");
        seen[n] = Some(r.id);
    }
    assert!(seen.iter().all(|s| s.is_some()));
}

#[test]
fn drop_shuts_the_pool_down_cleanly() {
    let w = worker(3);
    let _ = w.submit(Box::new(|_| Ok(json!(null))));
    drop(w); // joins all threads
    // A new worker can be built right after.
    let w2 = worker(1);
    let id = w2.submit(Box::new(|_| Ok(json!(1))));
    assert_eq!(
        w2.results().recv_timeout(Duration::from_secs(5)).unwrap().id,
        id
    );
}
