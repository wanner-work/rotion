//! Quick Look: a file shown in macOS's own preview panel, floating over the window (scroll,
//! zoom, page thumbnails, search, "Open with Preview"; Esc closes it).
//!
//! The panel gets this module's data source directly. It would also look for a controller in
//! the responder chain, but finds none in a winit window (methods added to the window and
//! application classes were never asked), and without a data source it shows "No items
//! selected".
#![allow(unsafe_code)]
use std::cell::RefCell;
use std::path::Path;

use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_foundation::{NSInteger, NSString, NSURL};
use objc2_quick_look_ui::{QLPreviewItem, QLPreviewPanel, QLPreviewPanelDataSource};

#[derive(Default)]
struct Items {
    urls: RefCell<Vec<Retained<NSURL>>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RotionQuickLookSource"]
    #[ivars = Items]
    struct Source;

    unsafe impl NSObjectProtocol for Source {}

    unsafe impl QLPreviewPanelDataSource for Source {
        #[unsafe(method(numberOfPreviewItemsInPreviewPanel:))]
        fn count(&self, _panel: Option<&QLPreviewPanel>) -> NSInteger {
            self.ivars().urls.borrow().len() as NSInteger
        }

        #[unsafe(method(previewPanel:previewItemAtIndex:))]
        fn item(&self, _panel: Option<&QLPreviewPanel>, index: NSInteger) -> *mut ProtocolObject<dyn QLPreviewItem> {
            let urls = self.ivars().urls.borrow();
            match usize::try_from(index).ok().and_then(|i| urls.get(i)) {
                // Autoreleased, as a method outside the alloc/new/copy families returns it.
                Some(url) => Retained::autorelease_return(ProtocolObject::from_retained(url.clone())),
                None => std::ptr::null_mut(),
            }
        }
    }
);

impl Source {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Items::default());
        // SAFETY: `NSObject`'s designated initializer.
        unsafe { msg_send![super(this), init] }
    }
}

thread_local! {
    static SOURCE: RefCell<Option<Retained<Source>>> = const { RefCell::new(None) };
}

fn source(mtm: MainThreadMarker) -> Retained<Source> {
    SOURCE.with(|cell| cell.borrow_mut().get_or_insert_with(|| Source::new(mtm)).clone())
}

/// Shows `path` in Quick Look; an open panel switches to it. False off the main thread.
pub fn show(path: &Path) -> bool {
    let Some(mtm) = MainThreadMarker::new() else { return false };
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    *source(mtm).ivars().urls.borrow_mut() = vec![url];
    let source = source(mtm);
    // SAFETY: main-thread AppKit calls on the shared panel; the data source lives in a
    // thread-local for the app's lifetime.
    unsafe {
        let Some(panel) = QLPreviewPanel::sharedPreviewPanel(mtm) else { return false };
        if !panel.isVisible() {
            panel.makeKeyAndOrderFront(None);
        }
        // Whoever controls the panel, it previews this file.
        panel.setDataSource(Some(ProtocolObject::from_ref(&*source)));
        panel.reloadData();
        panel.setCurrentPreviewItemIndex(0);
    }
    true
}

/// Closes the panel when it shows (logout).
pub fn close() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    // SAFETY: main-thread AppKit calls on the shared panel.
    unsafe {
        if QLPreviewPanel::sharedPreviewPanelExists(mtm)
            && let Some(panel) = QLPreviewPanel::sharedPreviewPanel(mtm)
            && panel.isVisible()
        {
            panel.orderOut(None);
        }
    }
    SOURCE.with(|cell| {
        if let Some(source) = cell.borrow().as_ref() {
            source.ivars().urls.borrow_mut().clear();
        }
    });
}