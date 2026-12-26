//! Native login window: NSWindow + WKWebView on app.notion.com/login.
//!
//! A simple NSTimer (0.5 s) polls WKHTTPCookieStore::getAllCookies until
//! both 'token_v2' and 'notion_user_id' exist for a notion.com domain, then
//! closes the window and hands the Session (including the cookie expiry
//! date) to the completion callback. The WKWebsiteDataStore is the DEFAULT,
//! persistent one so Google/SSO logins work as well as possible.
//!
//! Providers that sign in through a popup (Microsoft, Apple, some SSO) call
//! window.open: a WKUIDelegate opens those in their own window with the
//! configuration WebKit hands over (so window.opener and postMessage work) and
//! closes it when the page calls window.close().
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
    NSArray, NSDate, NSHTTPCookie, MainThreadMarker, NSObject, NSObjectProtocol, NSNotification,
    NSPoint, NSRect, NSSize, NSString, NSTimer, NSURL, NSURLRequest,
};
use objc2_web_kit::{
    WKHTTPCookieStore, WKNavigationAction, WKUIDelegate, WKWebView, WKWebViewConfiguration,
    WKWebsiteDataStore, WKWindowFeatures,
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
/// Popup size when the page does not ask for one.
const POPUP_SIZE: (f64, f64) = (500.0, 640.0);

/// Completion callback handed to open_login_window.
/// It may run on a worker thread (the cookies are verified against the API first).
pub type LoginDone = Box<dyn FnOnce(Result<Session, LoginError>) + Send>;

/// Everything the polling blocks need to reach. Main-thread only.
struct LoginState {
    on_done: Option<LoginDone>,
    done: bool,
    window: Option<Retained<NSWindow>>,
    webview: Option<Retained<WKWebView>>,
    data_store: Option<Retained<WKWebsiteDataStore>>,
    timer: Option<Retained<NSTimer>>,
    /// Sign-in popups (window.open) and their web views, newest last.
    popups: Vec<(Retained<NSWindow>, Retained<WKWebView>)>,
}

type Shared = Arc<Mutex<LoginState>>;

// The NSWindow delegate is a weak property, so we keep the delegate alive
// here for the lifetime of the main thread (the login window is a rare,
// one-shot thing).
thread_local! {
    static DELEGATES: RefCell<Vec<Retained<LoginWindowDelegate>>> = const { RefCell::new(Vec::new()) };
    // WKWebView.UIDelegate is weak too.
    static UI_DELEGATES: RefCell<Vec<Retained<LoginUIDelegate>>> = const { RefCell::new(Vec::new()) };
}

define_class!(
    // SAFETY:
    // - The superclass NSObject does not have any subclassing requirements.
    // - LoginUIDelegate does not implement Drop.
    // - The method signatures match WKUIDelegate.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = LoginDelegateIvars]
    struct LoginUIDelegate;

    unsafe impl NSObjectProtocol for LoginUIDelegate {}

    unsafe impl WKUIDelegate for LoginUIDelegate {
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create_web_view(
            &self,
            _web_view: &WKWebView,
            configuration: &WKWebViewConfiguration,
            _navigation_action: &WKNavigationAction,
            window_features: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            unsafe { open_popup(self, configuration, window_features) }
        }

        #[unsafe(method(webViewDidClose:))]
        fn web_view_did_close(&self, web_view: &WKWebView) {
            close_popup(&self.ivars().shared, web_view);
        }
    }
);

/// window.open from a login page: a new window whose web view uses the configuration
/// WebKit passes in (required, and what keeps window.opener connected).
unsafe fn open_popup(
    delegate: &LoginUIDelegate,
    configuration: &WKWebViewConfiguration,
    features: &WKWindowFeatures,
) -> Option<Retained<WKWebView>> {
    let mtm = delegate.mtm();
    let shared = &delegate.ivars().shared;
    let (parent_frame, done) = {
        let state = shared.lock().unwrap();
        (state.window.as_ref().map(|w| w.frame()), state.done)
    };
    if done {
        return None;
    }
    let width = features.width().map_or(POPUP_SIZE.0, |n| n.doubleValue()).max(320.0);
    let height = features.height().map_or(POPUP_SIZE.1, |n| n.doubleValue()).max(320.0);
    let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height));

    let webview = WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), frame, configuration);
    webview.setCustomUserAgent(Some(&NSString::from_str(SAFARI_USER_AGENT)));
    // Popups may open popups of their own.
    webview.setUIDelegate(Some(ProtocolObject::from_ref(delegate)));

    let window = NSWindow::initWithContentRect_styleMask_backing_defer(
        NSWindow::alloc(mtm),
        frame,
        NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable
            | NSWindowStyleMask::Resizable,
        NSBackingStoreType::Buffered,
        false,
    );
    // Owned through the Retained handle, as the main login window.
    window.setReleasedWhenClosed(false);
    window.setTitle(&NSString::from_str("Log in to Notion"));
    let content_view: &NSView = webview.as_ref();
    window.setContentView(Some(content_view));
    match parent_frame {
        // Cascade it over the login window.
        Some(parent) => window.setFrameTopLeftPoint(NSPoint::new(
            parent.origin.x + 32.0,
            parent.origin.y + parent.size.height - 32.0,
        )),
        None => window.center(),
    }
    window.makeKeyAndOrderFront(None);

    shared.lock().unwrap().popups.push((window, webview.clone()));
    Some(webview)
}

/// window.close() in a popup: close its window. The web view and window stay retained
/// (until the login ends): this runs inside the web view's own callback.
fn close_popup(shared: &Shared, web_view: &WKWebView) {
    let window = {
        let state = shared.lock().unwrap();
        state
            .popups
            .iter()
            .find(|(_, view)| std::ptr::eq::<WKWebView>(&**view, web_view))
            .map(|(window, _)| window.clone())
    };
    if let Some(window) = window {
        window.close();
    }
}

/// Closes every popup window (when the login ends either way). Call without the lock held.
fn close_popups(popups: &[(Retained<NSWindow>, Retained<WKWebView>)]) {
    for (window, _) in popups {
        window.close();
    }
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
    // Sign-in buttons open their popup from script; WebKit blocks that by default.
    config.preferences().setJavaScriptCanOpenWindowsAutomatically(true);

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
    // We own the window through a Retained handle. AppKit's default for windows made in
    // code is to release them on close as well, which over-released the window and
    // crashed the app in the next autorelease pool pop right after a successful login.
    window.setReleasedWhenClosed(false);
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
        popups: Vec::new(),
    }));

    // UI delegate: sign-in popups (window.open / window.close).
    let ui_delegate: Retained<LoginUIDelegate> = {
        let this = LoginUIDelegate::alloc(mtm).set_ivars(LoginDelegateIvars { shared: shared.clone() });
        unsafe { msg_send![super(this), init] }
    };
    UI_DELEGATES.with(|d| d.borrow_mut().push(ui_delegate.clone()));
    webview.setUIDelegate(Some(ProtocolObject::from_ref(&*ui_delegate)));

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

/// Signs the login web view out (logout): removes every cookie and all other website data
/// from its persistent store, so the next login window starts at the sign-in page instead of
/// picking up the old Notion (or Google/Microsoft) session. The store only serves the login
/// window. Asynchronous; a no-op off the main thread.
pub fn clear_login_data() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    unsafe {
        let store = WKWebsiteDataStore::defaultDataStore(mtm);
        let types = WKWebsiteDataStore::allWebsiteDataTypes(mtm);
        let done = RcBlock::new(|| log::info!("login web view data cleared"));
        store.removeDataOfTypes_modifiedSince_completionHandler(&types, &NSDate::distantPast(), &done);
    }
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

/// Runs inside the getAllCookies completion. The persistent cookie store can hold several
/// `token_v2`/`notion_user_id` cookies (stale ones from earlier logins, host-only and
/// domain cookies side by side), so every combination is a candidate: once the web view has
/// left the login pages, the window closes and a worker keeps the first candidate the API
/// accepts. Taking whichever cookie came last let a stale token through, which then failed
/// with "session expired" right after a successful login.
fn handle_cookies(shared: &Shared, cookies: &NSArray<NSHTTPCookie>) {
    let mut tokens: Vec<(String, Option<i64>)> = Vec::new();
    let mut users: Vec<String> = Vec::new();
    let mut extras = Session::new("", "");
    for cookie in cookies.iter() {
        let domain = cookie.domain().to_string();
        if !domain.contains("notion.com") {
            continue;
        }
        let name = cookie.name().to_string();
        let value = cookie.value().to_string();
        if value.is_empty() {
            continue;
        }
        match name.as_str() {
            "token_v2" => {
                let expires = cookie.expiresDate().map(|d| d.timeIntervalSince1970() as i64);
                if !tokens.iter().any(|(v, _)| v == &value) {
                    tokens.push((value, expires));
                }
            }
            "notion_user_id" => {
                if !users.contains(&value) {
                    users.insert(0, value);
                }
            }
            "notion_users" => {
                // URL-encoded JSON array of the signed-in user ids (account switcher).
                for id in decode_user_list(&value) {
                    if !users.contains(&id) {
                        users.push(id);
                    }
                }
                extras.notion_users = Some(value);
            }
            "device_id" => extras.device_id = Some(value),
            "file_token" => extras.file_token = Some(value),
            _ => {}
        }
    }
    if tokens.is_empty() || users.is_empty() {
        return;
    }
    let mut state = shared.lock().unwrap();
    if state.done {
        return;
    }
    // Still on the login pages: the user is signing in (cookies may be stale or partial).
    let on_login_page = state.webview.as_ref().is_some_and(|webview| unsafe {
        webview.URL().map(|url| url.absoluteString().map(|s| s.to_string()).unwrap_or_default())
            .is_none_or(|url| url.contains("/login") || url.contains("/signup") || url.contains("/onboarding"))
    });
    if on_login_page {
        return;
    }
    state.done = true;
    if let Some(timer) = state.timer.take() {
        timer.invalidate();
    }
    // The web view and its data store stay alive (the state is kept by the window
    // delegate): this runs inside their own cookie-store completion, and releasing them
    // here would free objects WebKit is still calling into.
    let window = state.window.clone();
    let popups = state.popups.clone();
    let on_done = state.on_done.take();
    drop(state);
    close_popups(&popups);
    if let Some(window) = window {
        // Triggers windowWillClose, which sees done=true and stays quiet.
        window.close();
    }
    let Some(on_done) = on_done else { return };
    let mut candidates = Vec::new();
    for user in &users {
        for (token, expires) in &tokens {
            let mut session = extras.clone();
            session.token_v2 = token.clone();
            session.user_id = user.clone();
            session.expires_at = *expires;
            candidates.push(session);
        }
    }
    std::thread::Builder::new()
        .name("notion-login-verify".into())
        .spawn(move || on_done(verify(candidates)))
        .expect("login verify thread");
}

/// The first candidate session the API accepts for its own user.
fn verify(candidates: Vec<Session>) -> Result<Session, LoginError> {
    let count = candidates.len();
    let mut last = String::new();
    for session in candidates {
        let client = crate::Client::new(session.clone(), crate::FALLBACK_CLIENT_VERSION);
        match client.load_user_content() {
            Ok(value) if value["recordMap"]["notion_user"].get(&session.user_id).is_some() => return Ok(session),
            Ok(_) => last = "the session belongs to another user".into(),
            Err(err) => last = err.to_string(),
        }
    }
    Err(LoginError::Failed(format!("Notion did not accept the login ({count} cookie combination(s) tried; last: {last})")))
}

/// User ids in the `notion_users` cookie (`%5B%22<id>%22%2C…%5D`).
fn decode_user_list(value: &str) -> Vec<String> {
    let decoded = value.replace("%22", "\"").replace("%2C", ",").replace("%5B", "[").replace("%5D", "]");
    serde_json::from_str::<Vec<String>>(&decoded).unwrap_or_default()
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
    let popups = std::mem::take(&mut state.popups);
    let on_done = state.on_done.take();
    drop(state);
    close_popups(&popups);
    if let Some(on_done) = on_done {
        on_done(Err(LoginError::Canceled));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn decodes_the_account_switcher_cookie() {
        // Shape as in the web client: `[%22<id>%22]`, and fully encoded.
        assert_eq!(super::decode_user_list("[%22a-1%22]"), vec!["a-1".to_owned()]);
        assert_eq!(super::decode_user_list("%5B%22a%22%2C%22b%22%5D"), vec!["a".to_owned(), "b".to_owned()]);
        assert!(super::decode_user_list("garbage").is_empty());
    }
}
