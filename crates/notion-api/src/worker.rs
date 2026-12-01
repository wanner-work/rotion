//! ApiWorker: a small thread pool that runs blocking API jobs off the UI
//! thread and reports results through a crossbeam channel the UI can poll.
//!
//! The worker owns the shared Client; jobs are closures
//! 'FnOnce(&Client) -> Result<Value, Error>' submitted from anywhere, and
//! every result comes back tagged with the job id it belongs to.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crossbeam_channel::{unbounded, Receiver, Sender};
use serde_json::Value;

use crate::client::Client;
use crate::error::Error;

/// A blocking job: gets the shared client, returns JSON or an error.
pub type Job = Box<dyn FnOnce(&Client) -> Result<Value, Error> + Send + 'static>;

/// A finished job, tagged with the id returned by submit().
#[derive(Debug)]
pub struct WorkerResult {
    pub id: u64,
    pub result: Result<Value, Error>,
}

/// Fixed-size thread pool around one shared Client.
///
/// The UI thread never blocks: submit() only queues, and results arrive on
/// the receiver returned by results(); poll it with try_recv() from a tick
/// or event handler.
pub struct ApiWorker {
    client: Arc<Client>,
    jobs_tx: Option<Sender<JobMsg>>,
    results_rx: Receiver<WorkerResult>,
    handles: Vec<std::thread::JoinHandle<()>>,
    next_id: Arc<AtomicU64>,
}

enum JobMsg {
    Run(u64, Job),
}

impl ApiWorker {
    /// Spawns 'threads' workers around the given client (4 is a good size).
    pub fn new(client: Arc<Client>, threads: usize) -> ApiWorker {
        Self::with_waker(client, threads, Arc::new(|| {}))
    }

    /// Calls `wake` after a result is queued, so an idle UI can drain it.
    pub fn with_waker(client: Arc<Client>, threads: usize, wake: Arc<dyn Fn() + Send + Sync>) -> ApiWorker {
        let (jobs_tx, jobs_rx) = unbounded::<JobMsg>();
        let (results_tx, results_rx) = unbounded::<WorkerResult>();
        let next_id = Arc::new(AtomicU64::new(0));
        let mut handles = Vec::with_capacity(threads);
        for _ in 0..threads.max(1) {
            let jobs_rx = jobs_rx.clone();
            let results_tx = results_tx.clone();
            let client = client.clone();
            let wake = wake.clone();
            handles.push(std::thread::spawn(move || {
                while let Ok(JobMsg::Run(id, job)) = jobs_rx.recv() {
                    let result = job(&client);
                    // The UI is gone: dropping results is fine then.
                    if results_tx.send(WorkerResult { id, result }).is_ok() { wake(); }
                }
            }));
        }
        ApiWorker {
            client,
            jobs_tx: Some(jobs_tx),
            results_rx,
            handles,
            next_id,
        }
    }

    /// Queues a job and returns its id. Results arrive on results().
    pub fn submit(&self, job: Job) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        if let Some(tx) = &self.jobs_tx {
            // The worker was dropped concurrently: the job is lost, which is
            // the same outcome as a lost connection.
            let _ = tx.send(JobMsg::Run(id, job));
        }
        id
    }

    /// The results channel; poll with try_recv() from the UI thread.
    pub fn results(&self) -> &Receiver<WorkerResult> {
        &self.results_rx
    }

    /// The shared client (e.g. for set_space_id / kill-switch control).
    pub fn client(&self) -> &Arc<Client> {
        &self.client
    }

    /// Number of worker threads.
    pub fn threads(&self) -> usize {
        self.handles.len()
    }
}

impl Drop for ApiWorker {
    fn drop(&mut self) {
        // Dropping the sender makes every worker loop exit.
        self.jobs_tx.take();
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
#[path = "worker_tests.rs"]
mod tests;
