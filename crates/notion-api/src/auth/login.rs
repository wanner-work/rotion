//! Native login window: NSWindow + WKWebView on app.notion.com/login.
//!
//! A simple NSTimer (0.5 s) polls WKHTTPCookieStore::getAllCookies until
//! both 'token_v2' and 'notion_user_id' exist for a notion.com domain, then
//! closes the window and hands the Session (including the cookie expiry
//! date) to the completion callback. The WKWebsiteDataStore is the DEFAULT,
//! persistent one so Google/SSO logins work as well as possible.
//!
//! open_login_window() must be called on the main thread -- the app runs
//! inside Rune/winit's NSApplication, so that is where the UI lives. The
//! callback fires on the main thread too; marshal the Session to a worker
//! thread there.

// This module is a thin ObjC shim; keeping every call in one unsafe block
// per function reads clearer than nesting dozens of them.
#![allow(unsafe_op_in_unsafe_fn)]
// The login state is intentionally main-thread-only: NSWindow and
// WKWebView are !Send, so the shared Arc never crosses threads.
#![allow(clippy::arc_with_non_send_sync)]

use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::DefinedClass;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSView, NSWindow, NSWindowDelegate, NSWindowStyleMask,
};
use objc2_foundation::{
    NSArray, NSHTTPCookie, MainThreadMarker, NSObject, NSObjectProtocol, NSNotification,
    NSPoint, NSRect, NSSize, NSString, NSTimer, NSURL, NSURLRequest,
};
use objc2_web_kit::{
    WKHTTPCookieStore, WKWebView, WKWebViewConfiguration, WKWebsiteDataStore,
};

use crate::error::LoginError;
use crate::session::Session;

/// Where the login web view goes.
pub const LOGIN_URL: &str = "https://app.notion.com/login";
/// Safari-like UA: Google/SSO reject unknown or non-browser agents.
const SAFARI_USER_AGENT: &str =
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Safari/605.1.15";
/// Cookie polling interval (seconds).
const POLL_INTERVAL: f64 = 0.5;

/// Completion callback handed to open_login_window.
pub type LoginDone = Box<dyn FnOnce(Result<Session, LoginError>)>;

/// Everything the polling blocks need to reach. Main-thread only.
struct LoginState {
    on_done: Option<LoginDone>,
    done: bool,
    window: Option<Retained<NSWindow>>,
    webview: Option<Retained<WKWebView>>,
    data_store: Option<Retained<WKWebsiteDataStore>>,
    timer: Option<Retained<NSTimer>>,
}

type Shared = Arc<Mutex<LoginState>>;

// The NSWindow delegate is a weak property, so we keep the delegate alive
// here for the lifetime of the main thread (the login window is a rare,
// one-shot thing).
thread_local! {
    static DELEGATES: RefCell<Vec<Retained<LoginWindowDelegate>>> = const { RefCell::new(Vec::new()) };
}

struct LoginDelegateIvars {
    shared: Shared,
}

define_class!(
    // SAFETY:
    // - The superclass NSObject does not have any subclassing requirements.
    // - LoginWindowDelegate does not implement Drop.
    // - Handler parameters are correct: windowWillClose: takes a notification.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = LoginDelegateIvars]
    struct LoginWindowDelegate;

    unsafe impl NSObjectProtocol for LoginWindowDelegate {}

    unsafe impl NSWindowDelegate for LoginWindowDelegate {
        #[unsafe(method(windowWillClose:))]
        #[allow(non_snake_case)]
        fn windowWillClose(&self, _notification: &NSNotification) {
            window_was_closed(&self.ivars().shared);
        }
    }
);

/// Opens the native login window.
///
/// Call on the main thread. When the user completes the login, the window
/// closes and 'on_done' receives the Session built from the web view's
/// cookies; if the user closes the window first, it receives
/// LoginError::Canceled. 'on_done' runs on the main thread.
pub fn open_login_window(on_done: LoginDone) {
    let Some(mtm) = MainThreadMarker::new() else {
        // Windowing is main-thread-only; this is a programming error.
        panic!("open_login_window must be called on the main thread");
    };
    unsafe {
        let shared = open_login_window_inner(mtm, on_done);
        // Start the cookie polling timer.
        start_polling(mtm, shared);
    }
}

unsafe fn open_login_window_inner(mtm: MainThreadMarker, on_done: LoginDone) -> Shared {
    // Persistent, default data store: Google/SSO logins keep their state.
    let data_store = WKWebsiteDataStore::defaultDataStore(mtm);
    let config = WKWebViewConfiguration::new(mtm);
    config.setWebsiteDataStore(&data_store);

    let webview = WKWebView::initWithFrame_configuration(
        WKWebView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(480.0, 640.0)),
        &config,
    );
    webview.setCustomUserAgent(Some(&NSString::from_str(SAFARI_USER_AGENT)));

    let window = NSWindow::initWithContentRect_styleMask_backing_defer(
        NSWindow::alloc(mtm),
        NSRect::new(NSPoint::new(120.0, 200.0), NSSize::new(480.0, 640.0)),
        NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable
            | NSWindowStyleMask::Resizable,
        NSBackingStoreType::Buffered,
        false,
    );
    window.setTitle(&NSString::from_str("Log in to Notion"));
    let content_view: &NSView = webview.as_ref();
    window.setContentView(Some(content_view));
    window.makeKeyAndOrderFront(None);

    let shared: Shared = Arc::new(Mutex::new(LoginState {
        on_done: Some(on_done),
        done: false,
        window: Some(window.clone()),
        webview: Some(webview.clone()),
        data_store: Some(data_store),
        timer: None,
    }));

    // Delegate for the "window closed before login" case.
    let delegate: Retained<LoginWindowDelegate> = {
        let this = LoginWindowDelegate::alloc(mtm)
            .set_ivars(LoginDelegateIvars { shared: shared.clone() });
        unsafe { msg_send![super(this), init] }
    };
    DELEGATES.with(|d| d.borrow_mut().push(delegate.clone()));
    window.setDelegate(Some(&ProtocolObject::from_retained(delegate)));

    // Navigate.
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(LOGIN_URL)) {
        let request = NSURLRequest::requestWithURL(&url);
        let _ = webview.loadRequest(&request);
    }
    shared
}

unsafe fn start_polling(mtm: MainThreadMarker, shared: Shared) {
    let poll_shared = shared.clone();
    // SAFETY: the block only touches main-thread state; it is not moved
    // across threads (the run loop fires it on the thread it was created
    // on), so the "block must be sendable" requirement is satisfied in
    // practice.
    let timer_block = RcBlock::new(move |_timer: std::ptr::NonNull<NSTimer>| {
        poll_cookies(mtm, &poll_shared);
    });
    let timer = unsafe {
        NSTimer::scheduledTimerWithTimeInterval_repeats_block(POLL_INTERVAL, true, &timer_block)
    };
    shared.lock().unwrap().timer = Some(timer);
}

/// One poll iteration: ask the cookie store for all cookies and look for
/// the login pair.
unsafe fn poll_cookies(_mtm: MainThreadMarker, shared: &Shared) {
    {
        let state = shared.lock().unwrap();
        if state.done {
            return;
        }
    }
    let data_store = {
        let state = shared.lock().unwrap();
        match state.data_store.clone() {
            Some(store) => store,
            None => return,
        }
    };
    let cookie_shared = shared.clone();
    // SAFETY: as above, main-thread only block.
    let cookie_block = RcBlock::new(
        move |cookies: std::ptr::NonNull<NSArray<NSHTTPCookie>>| {
            let cookies: &NSArray<NSHTTPCookie> = unsafe { cookies.as_ref() };
            handle_cookies(&cookie_shared, cookies);
        },
    );
    let store: Retained<WKHTTPCookieStore> = unsafe { data_store.httpCookieStore() };
    unsafe { store.getAllCookies(&cookie_block) };
}

/// Runs inside the getAllCookies completion: checks for token_v2 +
/// notion_user_id and completes the login when both exist.
fn handle_cookies(shared: &Shared, cookies: &NSArray<NSHTTPCookie>) {
    let mut session = Session::new("", "");
    let mut saw_token = false;
    let mut saw_user = false;
    for cookie in cookies.iter() {
        let name = cookie.name().to_string();
        let domain = cookie.domain().to_string();
        if !domain.contains("notion.com") {
            continue;
        }
        let value = cookie.value().to_string();
        match name.as_str() {
            "token_v2" => {
                saw_token = true;
                session.token_v2 = value;
                // Expiry of the cookie = expiry of the session.
                if let Some(expires) = cookie.expiresDate() {
                    let secs = expires.timeIntervalSince1970();
                    session.expires_at = Some(secs as i64);
                }
            }
            "notion_user_id" => {
                saw_user = true;
                session.user_id = value;
            }
            "notion_users" => session.notion_users = Some(value),
            "device_id" => session.device_id = Some(value),
            "file_token" => session.file_token = Some(value),
            _ => {}
        }
    }
    if !(saw_token && saw_user) {
        return;
    }
    let mut state = shared.lock().unwrap();
    if state.done {
        return;
    }
    state.done = true;
    if let Some(timer) = state.timer.take() {
        timer.invalidate();
    }
    state.data_store = None;
    state.webview = None;
    let window = state.window.take();
    let on_done = state.on_done.take();
    drop(state);
    if let Some(window) = window {
        // Triggers windowWillClose, which sees done=true and stays quiet.
        window.close();
    }
    if let Some(on_done) = on_done {
        on_done(Ok(session));
    }
}

/// windowWillClose: cancel when the user closes the window before logging
/// in.
fn window_was_closed(shared: &Shared) {
    let mut state = shared.lock().unwrap();
    if state.done {
        return;
    }
    state.done = true;
    if let Some(timer) = state.timer.take() {
        timer.invalidate();
    }
    state.window = None;
    state.webview = None;
    state.data_store = None;
    let on_done = state.on_done.take();
    drop(state);
    if let Some(on_done) = on_done {
        on_done(Err(LoginError::Canceled));
    }
}
