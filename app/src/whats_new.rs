//! "What's new": after an update, the first launch of the new version shows the changes of
//! every release since the version that ran before, in the login screen's brand (app icon over
//! an orange glow and the faint grid, tight headline, one orange action).
//!
//! The version that ran last is kept in `<data dir>/last-version`. Without that file (a fresh
//! install, or the first version with this dialog) it only shows when a signed-in user's data
//! already exists, and then only the current release. Notes come from the public GitHub releases
//! API (`notion_update::notes`); offline, nothing is shown.

use crossbeam_channel::{Receiver, unbounded};
use notion_ui::icons;
use notion_update::notes::ReleaseNotes;
use rune::{Color, Cursor, El, Key, col, row, text};

use crate::session::{Brand, app_icon_pixels, brand_type, hero_grid};
use crate::state::AppState;
use crate::updater::VERSION;

const FILE: &str = "last-version";

#[derive(Default)]
pub struct WhatsNew {
    rx: Option<Receiver<Vec<ReleaseNotes>>>,
    /// The dialog's releases, newest first, while it is open.
    pub releases: Option<Vec<ReleaseNotes>>,
}

/// Starts the check on a worker: remembers this version and, when it is newer than the one
/// that ran last, fetches the notes in between.
pub fn start(s: &mut AppState) {
    let (sender, rx) = unbounded();
    let waker = s.waker.clone();
    s.updater.whats_new.rx = Some(rx);
    std::thread::Builder::new()
        .name("whats-new".into())
        .spawn(move || {
            let Some(dir) = notion_store::data_dir() else { return };
            let path = dir.join(FILE);
            let last = std::fs::read_to_string(&path).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
            let known_user = std::fs::read_dir(dir.join("users")).is_ok_and(|mut d| d.next().is_some());
            std::fs::create_dir_all(&dir).ok();
            std::fs::write(&path, VERSION).ok();
            let newer = match &last {
                Some(last) => notion_update::compare_versions(VERSION, last) == Some(std::cmp::Ordering::Greater),
                None => known_user,
            };
            if !newer {
                return;
            }
            match notion_update::notes::fetch(last.as_deref(), VERSION) {
                Ok(mut releases) => {
                    if last.is_none() {
                        releases.truncate(1);
                    }
                    if !releases.is_empty() {
                        sender.send(releases).ok();
                        if let Some(waker) = &waker {
                            waker();
                        }
                    }
                }
                Err(why) => log::warn!("what's new: {why}"),
            }
        })
        .ok();
}

/// Picks up the worker's notes and opens the dialog.
pub fn poll(s: &mut AppState, tx: &mut rune::Tx) -> bool {
    let Some(rx) = &s.updater.whats_new.rx else { return false };
    match rx.try_recv() {
        Ok(releases) => {
            s.updater.whats_new.rx = None;
            s.updater.whats_new.releases = Some(releases);
            tx.animated();
            true
        }
        Err(crossbeam_channel::TryRecvError::Disconnected) => {
            s.updater.whats_new.rx = None;
            false
        }
        Err(crossbeam_channel::TryRecvError::Empty) => false,
    }
}

fn close(s: &mut AppState, tx: &mut rune::Tx) {
    s.updater.whats_new.releases = None;
    tx.animated();
}

/// The dialog over the shell, while there are notes to show.
pub fn overlay(s: &AppState, dark: bool) -> Option<El> {
    let releases = s.updater.whats_new.releases.as_ref()?;
    let b = Brand::new(dark);

    let icon = rune::el()
        .key("whats-new-icon")
        .size(64.0, 64.0)
        .pixels_fit(app_icon_pixels(), rune::SurfaceFit::Fit)
        .shadow(10.0, 28.0, b.accent.alpha(if dark { 0.35 } else { 0.25 }))
        .a11y_hidden();
    let caption = row()
        .h(22.0)
        .px(9.0)
        .center_y()
        .radius(6.0)
        .fill(b.accent.alpha(if dark { 0.14 } else { 0.09 }))
        .child(
            text(format!("v{VERSION}"))
                .font(rune::TextStyle::new(11.0, 500.0).family(rune::tok::Family::SystemMono).lh(14.0).tracking(0.4))
                .color(b.accent),
        );
    let grid_line = if dark { Color::WHITE.alpha(0.07) } else { Color::BLACK.alpha(0.06) };
    let glow = b.accent.alpha(if dark { 0.22 } else { 0.13 });
    let header = col()
        .key("whats-new-header")
        .w_full()
        .pt(34.0)
        .pb(24.0)
        .px(32.0)
        .center()
        .radial_gradient([0.5, 0.0], [380.0, 220.0], [(0.0, glow), (0.6, glow.alpha(0.0)), (1.0, Color::TRANSPARENT)])
        .shape_with(move |size, _| hero_grid(size, grid_line))
        .child(icon)
        .child(rune::el().h(18.0))
        .child(caption)
        .child(rune::el().h(12.0))
        .child(text("What's new in Rotion").font(brand_type(26.0, 600.0, 31.0, -0.022)).color(b.fg))
        .child(rune::el().h(6.0))
        .child(
            text(if releases.len() > 1 { "Everything that changed since your last version." } else { "Here's what changed in this version." })
                .font(brand_type(14.0, 400.0, 20.0, -0.005))
                .color(b.fg_2),
        );

    let mut list = col().key("whats-new-list").w_full().px(32.0).pt(20.0).pb(8.0).gap(22.0);
    for (index, release) in releases.iter().enumerate() {
        let mut label = row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(
                text(format!("v{}", release.version))
                    .font(rune::TextStyle::new(11.5, 500.0).family(rune::tok::Family::SystemMono).lh(16.0))
                    .color(b.fg_3),
            );
        if index == 0 {
            label = label.child(
                row()
                    .h(18.0)
                    .px(6.0)
                    .center_y()
                    .radius(5.0)
                    .fill(b.accent)
                    .child(text("NEW").font(brand_type(10.0, 700.0, 12.0, 0.04)).color(b.on_accent)),
            );
        }
        let items = col().w_full().gap(12.0).children(release.items.iter().map(|item| {
            col()
                .w_full()
                .gap(2.0)
                .child(text(item.title.clone()).font(brand_type(14.0, 600.0, 20.0, -0.008)).color(b.fg).wrap().w_full())
                .children(item.detail.clone().map(|detail| {
                    text(detail).font(brand_type(13.0, 400.0, 18.0, 0.0)).color(b.fg_2).wrap().w_full()
                }))
        }));
        list = list.child(col().w_full().gap(12.0).child(label).child(items));
    }
    let body = col()
        .key("whats-new-scroll")
        .w_full()
        .max_h(300.0)
        .scroll(rune::ScrollSpec { stick_bottom: false })
        .scroll_edge_fade(18.0)
        .child(list);

    let all_releases = row()
        .key("whats-new-all")
        .h(32.0)
        .px(10.0)
        .center()
        .gap(6.0)
        .radius(8.0)
        .hover_fill(b.surface_2)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .role("link")
        .label("All releases")
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, b.accent.alpha(0.4))
        .cursor(Cursor::Pointer)
        .on_press_tx(|_s: &mut AppState, _tx| {
            let url = format!("https://github.com/{}/releases", notion_update::REPO);
            std::process::Command::new("/usr/bin/open").arg(url).spawn().ok();
        })
        .child(text("All releases").font(brand_type(13.0, 500.0, 18.0, 0.0)).color(b.fg_2))
        .child(icons::ic(&icons::ARROW_UP_RIGHT, 13.0, b.fg_3));
    let done = row()
        .key("whats-new-done")
        .h(40.0)
        .px(24.0)
        .center()
        .radius(10.0)
        .fill(b.accent)
        .hover_fill(b.accent_hover)
        .press_fill(b.accent.mix(Color::BLACK, 0.12))
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .press_scale(0.97)
        .shadow(8.0, 22.0, b.accent.alpha(if dark { 0.32 } else { 0.24 }))
        .role("button")
        .label("Got it")
        .focusable(true)
        .autofocus()
        .press_on_return()
        .focus_ring(2.0, 2.0, b.accent.alpha(0.45))
        .cursor(Cursor::Pointer)
        .on_key(|s: &mut AppState, event, tx| {
            if event.key == Key::Escape {
                close(s, tx);
                return true;
            }
            false
        })
        .on_press_tx(close)
        .child(text("Got it").font(brand_type(14.0, 600.0, 20.0, -0.01)).color(b.on_accent));
    let footer = row()
        .w_full()
        .px(24.0)
        .pt(14.0)
        .pb(22.0)
        .center_y()
        .child(all_releases)
        .child(row().grow(1.0))
        .child(done);

    let card = col()
        .key("whats-new-dialog")
        .w(500.0)
        .radius(18.0)
        .fill(b.surface)
        .border(1.0, b.line)
        .box_shadow(rune::Shadow { y: 24.0, blur: 64.0, color: Color::BLACK.alpha(if dark { 0.55 } else { 0.18 }), ..rune::Shadow::default() })
        .box_shadow(rune::Shadow { y: 4.0, blur: 12.0, color: Color::BLACK.alpha(if dark { 0.3 } else { 0.06 }), ..rune::Shadow::default() })
        .clip_rounded(18.0)
        .role("dialog")
        .label("What's new in Rotion")
        .transition(rune::Transition::scale(0.96).combined(rune::Transition::opacity()))
        .child(header)
        .child(rune::el().w_full().h(1.0).fill(b.line))
        .child(body)
        .child(footer)
        .modal_trap();

    let scrim = col()
        .key("whats-new-scrim")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(Color::BLACK.alpha(if dark { 0.55 } else { 0.28 }))
        .transition(rune::Transition::opacity())
        .on_press_tx(close);
    Some(
        col()
            .key("whats-new-overlay")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .center()
            .child(scrim)
            .child(card),
    )
}

/// The `whats-new` scene's notes.
pub fn sample() -> Vec<ReleaseNotes> {
    use notion_update::notes::NoteItem;
    let item = |title: &str, detail: Option<&str>| NoteItem { title: title.into(), detail: detail.map(Into::into) };
    vec![
        ReleaseNotes {
            version: VERSION.into(),
            items: vec![
                item("Reopen closed tabs", Some("⌘⇧T brings back the last closed tab in its old place, with its history and scroll")),
                item("Callouts", Some("Click the icon to change it; the handle drags the whole callout")),
                item("A new update button", None),
            ],
        },
        ReleaseNotes {
            version: "0.6.1".into(),
            items: vec![item("Tabs per workspace", Some("Switching restores each workspace's own tabs"))],
        },
        ReleaseNotes {
            version: "0.6.0".into(),
            items: vec![
                item("Page icons like Notion", Some("Header icon, Add icon, picker with emoji, Notion icons and links")),
                item("Tables edit like Confluence", Some("Rails, selection, menus, insertion previews")),
            ],
        },
    ]
}
