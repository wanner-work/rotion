//! Session storage in the macOS Keychain.
//!
//! The whole session is serialized as one JSON blob in a single keychain item
//! (service "com.wanner.notionrune", user "session"). Only this module talks
//! to the keychain; call it from a worker thread, never from the UI thread
//! (keychain access can block on user interaction).

use crate::{session::Session, Error};

/// Keychain service name (the app's bundle id).
pub const KEYCHAIN_SERVICE: &str = "com.wanner.notionrune";
/// Keychain item user/account name.
pub const KEYCHAIN_USER: &str = "session";

fn entry() -> Result<keyring::Entry, Error> {
    keyring::Entry::new(KEYCHAIN_SERVICE, KEYCHAIN_USER)
        .map_err(|e| Error::Keychain(e.to_string()))
}

/// Stores the session, replacing any previous one.
pub fn save_session(session: &Session) -> Result<(), Error> {
    let json = serde_json::to_string(session)
        .map_err(|e| Error::Keychain(e.to_string()))?;
    entry()?
        .set_password(&json)
        .map_err(|e| Error::Keychain(e.to_string()))
}

/// Loads the stored session, or None when nothing is stored yet.
pub fn load_session() -> Result<Option<Session>, Error> {
    let entry = entry()?;
    match entry.get_password() {
        Ok(json) => {
            let session: Session = serde_json::from_str(&json)
                .map_err(|e| Error::Keychain(format!("stored session is corrupt: {e}")))?;
            Ok(Some(session))
        }
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(Error::Keychain(e.to_string())),
    }
}

/// Deletes the stored session (logout). Ok when nothing was stored.
pub fn delete_session() -> Result<(), Error> {
    match entry()?.delete_credential() {
        Ok(()) => Ok(()),
        Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(Error::Keychain(e.to_string())),
    }
}
