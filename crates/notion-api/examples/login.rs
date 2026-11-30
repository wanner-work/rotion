//! Example: open the native Notion login window and report whether a
//! session was obtained (never the token itself).
//!
//! cargo run -p notion-api --example login

#[cfg(target_os = "macos")]
fn main() {
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
    use objc2_foundation::MainThreadMarker;

    let mtm = MainThreadMarker::new().expect("login example needs the main thread");
    {
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
        app.activate();

        notion_api::auth::login::open_login_window(Box::new(move |result| {
            match result {
                Ok(session) => {
                    // Only ever report facts, never the token.
                    let expires = session
                        .expires_at
                        .map(|e| e.to_string())
                        .unwrap_or_else(|| "unknown".into());
                    println!("login ok: user id present: {}", !session.user_id.is_empty());
                    println!("login ok: token expires at unix {expires}");
                }
                Err(e) => println!("login failed: {e}"),
            }
            // Quit once the window is done with us. stop() takes effect
            // on the next processed event (the window close is one).
            let mtm = MainThreadMarker::new().unwrap();
            NSApplication::sharedApplication(mtm).stop(None);
        }));

        app.run();
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("the login window is macOS-only");
}
