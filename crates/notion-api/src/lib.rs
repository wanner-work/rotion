//! notion-api: a client for Notion's internal web API
//! (app.notion.com/api/v3), as observed in the captures under
//! fixtures/notion-capture.
//!
//! Layout:
//! - [Session](session::Session) + [keychain](keychain) -- login state.
//! - [Client](client::Client) -- blocking endpoint calls with the exact
//!   browser headers, 429/Retry-After handling and the read-only kill
//!   switch. All methods block; run them on [ApiWorker](worker::ApiWorker).
//! - [endpoints](endpoints) are impl blocks on Client; request bodies are
//!   built in [bodies](bodies) and shaped 1:1 like the captures.
//! - [fetch_version](fetch_version) -- the current notion-client-version.
//! - [WriteSender](write_sender::WriteSender) -- the ~750 ms write batching
//!   loop with immediate structural flush.
//! - [auth::login](auth::login) -- the native WKWebView login window
//!   (macOS only).
//!
//! Nothing here depends on notion-model: everything flows through
//! serde_json::Value, so the record store can merge records its own way.

pub mod bodies;
pub mod client;
pub mod error;
pub mod fetch_version;
pub mod keychain;
pub mod session;
pub mod transport;
pub mod worker;
pub mod write_sender;

#[cfg(target_os = "macos")]
pub mod auth;
mod endpoints;

pub use client::{
    Client, BASE_URL, FALLBACK_CLIENT_VERSION, ORIGIN, USER_AGENT,
};
pub use error::{Error, LoginError};
pub use keychain::{delete_session, load_session, save_session};
pub use session::Session;
pub use transport::{HttpRequest, HttpResponse, Method, Transport, UreqTransport};
pub use worker::{ApiWorker, Job, WorkerResult};
pub use write_sender::{AckFn, WriteAck, WriteSender};

// Sibling test files, one per module.
#[cfg(test)]
#[path = "client_tests.rs"]
mod client_tests;

#[cfg(test)]
#[path = "session_tests.rs"]
mod session_tests;

#[cfg(test)]
#[path = "bodies_tests.rs"]
mod bodies_tests;

#[cfg(test)]
#[path = "endpoints_tests.rs"]
mod endpoints_tests;
