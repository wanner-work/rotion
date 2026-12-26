//! Native shell composition: a tinted window base, optional base-layer
//! sidebar and one rounded, hairline-edged page panel. Overlays mount at the
//! root so panel clipping never traps them.

use crate::state::{AppState, Phase, RowMenu};
use crate::tabs::Location;
use crate::{palette, session, sidebar, titlebar};
use notion_ui::{Pal, TextStyles as T, icons, widgets};
use rune::{Cx, El, col, row, text};

pub use crate::titlebar::{CHROME_INSET, LIGHTS_X, TITLEBAR_H};

pub fn root_view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let pal = Pal::from_cx(cx);
    let base = match s.phase {
        Phase::Launching => session::launching_view(s, cx),
        Phase::Onboarding => session::onboarding_view(s, cx),
        Phase::Ready => shell(s, cx, pal),
    };
    // The second window shows only its tabs and pages; dialogs belong to the main window.
    if s.role.is_second() {
        return base;
    }
    // "Move to Applications?" sits over every phase (it shows at launch, often before login).
    if let Some(overlay) = crate::move_prompt::overlay(s, pal) {
        return col().key("move-host").w_full().h_full().child(base.grow(1.0)).child(overlay);
    }
    base
}

fn shell(s: &AppState, cx: &mut Cx<AppState>, pal: &'static Pal) -> El {
    let body = row()
        .key("shell-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(notion_ui::style::SHELL_GUTTER)
        .pt(notion_ui::style::SHELL_GUTTER)
        .pb(notion_ui::style::SHELL_GUTTER)
        .gap(if s.sidebar_hidden { 0.0 } else { notion_ui::style::SHELL_GUTTER })
        .child(sidebar::sidebar_view(s, cx, pal))
        .child(page_panel(s, cx, pal));

    let mut root = col()
        .key("root")
        .w_full()
        .h_full()
        .on_paste_content(|s: &mut AppState, content, tx| {
            if matches!(s.tabs.active_tab().and_then(|tab| tab.current()).map(|entry| &entry.location), Some(Location::Page(_))) {
                AppState::editor_lens(s).on_paste(content, tx);
            }
        })
        .fill(pal.sidebar_bg)
        .child(titlebar::titlebar_view(s, cx, pal))
        .child(body);
    if s.workspace_menu {
        root = root.child(
            sidebar::workspace_menu(s, pal)
                .anchored("workspace-switcher", rune::Side::Top, rune::Align::Start, 6.0)
                .modal_tx(true, |s: &mut AppState, tx| {
                    s.workspace_menu = false;
                    tx.instant();
                }),
        );
    }
    if s.sync_info {
        root = root.child(
            sync_info(s, pal)
                .anchored("sync-status", rune::Side::Bottom, rune::Align::End, 6.0)
                .modal_tx(true, |s: &mut AppState, tx| {
                    s.sync_info = false;
                    tx.instant();
                }),
        );
    }
    if let Some(menu) = s.row_menu.clone() {
        root = root.child(
            sidebar::row_menu(s, &menu, pal)
                .anchored(menu.row_key.clone(), rune::Side::Bottom, rune::Align::End, 6.0)
                .modal_tx(true, |s: &mut AppState, tx| {
                    s.row_menu = None;
                    tx.instant();
                }),
        );
    }
    if let Some(index) = s.tab_menu.filter(|index| *index < s.tabs.tabs.len()) {
        root = root.child(
            crate::titlebar::tab_menu(s, index, pal)
                .anchored(crate::titlebar::tab_key(s.tabs.tabs[index].id), rune::Side::Bottom, rune::Align::Start, 6.0)
                .modal_tx(true, |s: &mut AppState, tx| {
                    s.tab_menu = None;
                    tx.instant();
                }),
        );
    }
    // The editor's ⋮⋮ block menu: at the root, it reaches over the sidebar like Notion's.
    if let Some(tab) = s.tabs.active_tab().filter(|tab| matches!(tab.current().map(|entry| &entry.location), Some(Location::Page(_)))) {
        if let Some(menu) = tab.editor.block_menu_overlay(&s.records, pal, AppState::editor_lens) {
            root = root.child(menu);
        }
    }
    if let Some(menu) = &s.db_menu {
        root = root.child(crate::db::menu::menu(s, pal).anchored(format!("db-row-{}", menu.page), rune::Side::Bottom, rune::Align::Start, 0.0).modal_tx(true, |s: &mut AppState, tx| { s.db_menu = None; tx.instant(); }));
    }
    if let Some(edit) = &s.db_value_edit {
        root = root.child(crate::db::edit::popover(s, pal)
            .anchored_fit(edit.anchor.clone(), rune::Side::Bottom, rune::Align::Start, 4.0)
            .anchored_unscaled()
            .modal_tx(true, |s: &mut AppState, tx| s.finish_db_value(tx)));
    }
    if s.quick_find.open {
        root = root.child(palette::overlay(s, pal));
    }
    if let Some(viewer) = crate::image_blocks::viewer(s, pal) {
        root = root.child(viewer);
    }
    if let Some(ghost) = crate::sidebar_dnd::ghost(s, pal) { root = root.child(ghost); }
    root.child(toast_stack(s, pal))
}

fn page_panel(s: &AppState, cx: &mut Cx<AppState>, pal: &'static Pal) -> El {
    let panel = col()
        .key("page-panel")
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .h_full()
        .fill(pal.bg)
        .radius(notion_ui::style::PANEL_RADIUS);
    notion_ui::style::raised(panel, pal.dark)
        .clip_soft(0.0)
        .motion(rune::Spring::new(0.24, 0.0))
        .child(panel_header(s, pal))
        .child(crate::page_host::page_view(s, cx, pal).grow(1.0).min_h(0.0))
        .child(crate::sync_progress::view(s, pal))
        // Find on page floats over the page's top right corner, below the header.
        .children(crate::page_find::bar(s, pal).map(|bar| bar.pin(None, Some(52.0), Some(14.0), None)))
}

fn panel_header(s: &AppState, pal: &'static Pal) -> El {
    let mut header = row()
        .key("page-header")
        .w_full()
        .h(48.0)
        .pl(12.0)
        .pr(12.0)
        .gap(8.0)
        .center_y()
        .window_drag()
        .child(breadcrumbs(s, pal).grow(1.0).shrink().min_w(0.0));
    // A blank tab (e.g. after closing every tab) shows no sync state or title.
    let blank = s.tabs.active_tab().and_then(|tab| tab.current()).is_none();
    if s.tabs
        .active_tab()
        .and_then(|tab| tab.current())
        .is_some_and(|entry| s.page_locked(entry.location.page_id()))
    {
        header = header.child(
            row()
                .key("page-locked")
                .h(28.0)
                .px(6.0)
                .gap(6.0)
                .center_y()
                .role("img")
                .label("Locked")
                .child(icons::ic(&icons::LOCK, 14.0, pal.text_muted))
                .child(text("Locked").font(T::CHROME).color(pal.text_muted)),
        );
    }
    if !blank {
        header = header.child(sync_button(s, pal));
    }
    if let Some(entry) = s.tabs.active_tab().and_then(|tab| tab.current()) {
        let page_id = entry.location.page_id().to_owned();
        let notion_id = page_id.clone();
        let link_id = page_id.clone();
        header = header.child(
            widgets::icon_button(
                pal,
                "Copy link",
                copy_link_glyph(pal),
                move |_: &mut AppState, tx| {
                    tx.copy(crate::writes::notion_url(&link_id));
                    LINK_COPIES.with(|c| c.set(c.get().wrapping_add(1)));
                    tx.instant();
                },
            )
            .key("page-copy-link")
            .no_window_drag(),
        );
        header = header.child(
            widgets::icon_button(
                pal,
                "Open in Notion",
                icons::ic(&icons::EXTERNAL_LINK, HEADER_ICON, pal.text_muted),
                move |s: &mut AppState, tx| s.open_in_notion(&notion_id, tx),
            )
            .key("page-open-in-notion")
            .no_window_drag(),
        );
        if s.active_space_view_id().is_some() && !s.read_only() {
            let favorite = s.is_favorite(&page_id);
            let favorite_id = page_id.clone();
            header = header.child(
                widgets::icon_button(
                    pal,
                    if favorite { "Remove from Favorites" } else { "Add to Favorites" },
                    sidebar::favorite_icon(favorite, HEADER_ICON, pal),
                    move |s: &mut AppState, tx| s.toggle_favorite(&favorite_id, tx),
                )
                .key("page-favorite")
                .no_window_drag(),
            );
        }
        header = header.child(
            widgets::icon_button(
                pal,
                "Page actions",
                icons::ic(&icons::MORE_HORIZONTAL, HEADER_ICON, pal.text_muted),
                move |s: &mut AppState, tx| {
                    s.row_menu = Some(RowMenu { page_id: page_id.clone(), row_key: "page-more".into() });
                    s.workspace_menu = false;
                    tx.instant();
                },
            )
            .key("page-more")
            .no_window_drag(),
        );
    }
    header
}

/// Find the page containing an inline view, walking through layout containers.
pub(crate) fn containing_page(s: &AppState, id: &str) -> Option<String> {
    let mut current = id.to_owned();
    let mut visited = std::collections::HashSet::new();
    while visited.insert(current.clone()) && visited.len() <= 20 {
        let record = s.records.get("block", &current)?;
        if record.value["parent_table"].as_str().is_some_and(|t| t != "block") { return None; }
        current = record.value["parent_id"].as_str()?.to_owned();
        if s.records.get("block", &current)?.value["type"] == "page" { return Some(current); }
    }
    None
}

/// Match a context page to the collection at any level of a nested breadcrumb.
pub(crate) fn page_embeds_collection(s: &AppState, page: &str, collection: &str) -> bool {
    inline_db_block(s, page, collection).is_some()
}

/// The inline database block in `page` showing `collection`, if any.
fn inline_db_block(s: &AppState, page: &str, collection: &str) -> Option<String> {
    crate::sidebar_tree::inline_dbs(&s.records, page)
        .into_iter()
        .find(|id| crate::db::collection_id(&s.records, id).as_deref() == Some(collection))
}

/// The teamspace owning a page, walking up its parent chain or matching the
/// team's top-level pages (older caches may omit block.parent_id).
pub(crate) fn owning_team(s: &AppState, block_id: &str) -> Option<String> {
    let mut current = Some(block_id.to_owned());
    let mut visited = std::collections::HashSet::new();
    while let Some(id) = current {
        if !visited.insert(id.clone()) || visited.len() > 20 {
            break;
        }
        let Some(record) = s.records.get("block", &id) else { break };
        let parent_table = record.value["parent_table"].as_str();
        let parent_id = record.value["parent_id"].as_str();
        if parent_table == Some("team")
            && parent_id.is_some_and(|team| s.records.team(team).is_some())
        {
            return parent_id.map(str::to_owned);
        }
        if let Some(team) = s.records.table("team").find_map(|(team_id, record)| {
            notion_model::Team(record)
                .pages()
                .any(|page| page == id)
                .then(|| team_id.to_owned())
        }) {
            return Some(team);
        }
        current = match parent_table {
            Some("collection") => parent_id
                .and_then(|collection| s.records.get("collection", collection))
                .and_then(|collection| collection.value["parent_id"].as_str().map(str::to_owned)),
            None | Some("block") => parent_id.map(str::to_owned),
            _ => None,
        };
    }
    None
}

/// Follow database rows through their collection back to the owning database block.
pub(crate) fn breadcrumb_chain(s: &AppState, id: &str) -> Vec<(String, String)> {
    let origin = s.tabs.active_tab().and_then(|tab| tab.current())
        .filter(|entry| entry.location.page_id() == id)
        .and_then(|entry| entry.database_origin.as_deref());
    breadcrumb_chain_with_origin(s, id, origin)
}

fn breadcrumb_chain_with_origin(s: &AppState, id: &str, origin: Option<&str>) -> Vec<(String, String)> {
    let mut chain = Vec::new();
    let mut current = Some(id.to_owned());
    let mut visited = std::collections::HashSet::new();
    while let Some(block_id) = current {
        if !visited.insert(block_id.clone()) || visited.len() > 20 { break; }
        let Some(record) = s.records.get("block", &block_id) else { break };
        let kind = record.value["type"].as_str().unwrap_or_default().to_owned();
        // Layout containers (columns, callouts, toggles, …) are walked through
        // but never shown: Notion lists only pages and databases.
        if block_id == id || matches!(kind.as_str(), "page" | "collection_view" | "collection_view_page") {
            let title = if matches!(kind.as_str(), "collection_view" | "collection_view_page") {
                crate::db::collection_id(&s.records, &block_id)
                    .and_then(|collection| s.records.get("collection", &collection))
                    .map(|collection| notion_model::Collection(collection).name())
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| s.records.display_title(&block_id))
            } else {
                s.records.display_title(&block_id)
            };
            chain.push((block_id.clone(), if title.is_empty() { "New page".into() } else { title }));
        }
        let parent_table = record.value["parent_table"].as_str();
        let parent = record.value["parent_id"].as_str();
        current = if parent_table == Some("collection") {
            // A row opened from an inline view belongs under the embedding page, with
            // the database block itself between them (Notion: Page / Database / Row).
            origin
                .filter(|page| parent.is_some_and(|collection| page_embeds_collection(s, page, collection)))
                .and_then(|page| parent.and_then(|collection| inline_db_block(s, page, collection)))
                .or_else(|| parent.and_then(|id| {
                    s.records.get("collection", id)
                        .and_then(|c| c.value["parent_id"].as_str().map(str::to_owned))
                        // Older caches can omit collection parent metadata. Use a known DB
                        // reference until the background collection fetch fills it in.
                        .or_else(|| s.records.iter().find_map(|(table, block, _)| {
                            (table == "block" && crate::db::collection_id(&s.records, block).as_deref() == Some(id)).then(|| block.to_owned())
                        }))
                }))
        } else if kind == "collection_view" {
            // An inline database sits in its page's content tree (possibly inside
            // columns, toggles, callouts): jump straight to the containing page.
            containing_page(s, &block_id)
                .or_else(|| origin.filter(|page| {
                    crate::db::collection_id(&s.records, &block_id)
                        .is_some_and(|collection| page_embeds_collection(s, page, &collection))
                }).map(str::to_owned))
                .or_else(|| parent_table.is_none_or(|t| t == "block").then(|| parent.map(str::to_owned)).flatten())
        } else if parent_table.is_none_or(|t| t == "block") {
            parent.map(str::to_owned)
        } else { None };
    }
    chain.reverse();
    chain
}

fn breadcrumbs(s: &AppState, pal: &'static Pal) -> El {
    let Some(entry) = s.tabs.active_tab().and_then(|tab| tab.current().cloned()) else {
        return row().key("breadcrumbs").h(28.0).center_y();
    };
    let location = entry.location.clone();
    let id = location.page_id().to_owned();

    let chain = breadcrumb_chain(s, &id);
    let last = chain.len().saturating_sub(1);
    let mut crumbs = row().key("breadcrumbs").min_w(0.0).h(30.0).center_y();
    let mut first = true;

    // Root crumb: the owning teamspace (Notion shows "Alpenglow HQ / …") or the
    // workspace for pages outside a teamspace; rounded avatar + muted name.
    if let Some(team_id) = chain.first().and_then(|(block_id, _)| owning_team(s, block_id)) {
        let (team_name, team_icon) = s
            .records
            .team(&team_id)
            .map(|team| (team.name(), team.icon().map(str::to_owned)))
            .unwrap_or_default();
        let name = if team_name.is_empty() { "Teamspace".to_owned() } else { team_name };
        crumbs = crumbs.child(
            row()
                .key(format!("crumb-team-{team_id}"))
                .h(28.0)
                .px(6.0)
                .gap(8.0)
                .center_y()
                .radius(6.0)
                .shrink()
                .min_w(0.0)
                .child(crate::icon_view::team(s, team_icon.as_deref(), &name, &team_id, pal, 18.0))
                .child(text(name).font(T::CHROME).color(pal.text_muted).truncate().max_w(160.0)),
        );
        first = false;
    } else if let Some(space) = s.spaces.iter().find(|space| Some(&space.id) == s.active_space.as_ref()) {
        crumbs = crumbs.child(
            row()
                .key("crumb-workspace")
                .h(28.0)
                .px(6.0)
                .gap(8.0)
                .center_y()
                .radius(6.0)
                .shrink()
                .min_w(0.0)
                .child(crate::icon_view::workspace(s, space.icon.as_deref(), &space.name, &space.id, pal, 18.0))
                .child(text(space.name.clone()).font(T::CHROME).color(pal.text_muted).truncate().max_w(160.0)),
        );
        first = false;
    }
    for (index, (block_id, title)) in chain.into_iter().enumerate() {
        let active = index == last;
        if !first {
            crumbs = crumbs.child(slash(pal));
        }
        first = false;
        let mut item = row()
            .key(format!("crumb-{block_id}"))
            .h(28.0)
            .px(6.0)
            .gap(8.0)
            .center_y()
            .radius(6.0)
            .hover_fill(pal.hover)
            .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
            .role("button")
            .label(title.clone())
            .max_w(if active { 360.0 } else { 200.0 })
            .shrink()
            .min_w(0.0)
            .no_window_drag();
        let crumb_location = if active { location.clone() } else { Location::Page(block_id.clone()) };
        if let Some(icon) = titlebar::page_icon(s, &crumb_location) {
            item = item.child(crate::icon_view::page(s, Some(&icon), &block_id, pal, 18.0));
        }
        let target = block_id.clone();
        crumbs = crumbs.child(
            item.cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut AppState, tx| {
                let is_db = s.records.block(&target).is_some_and(|b| {
                    matches!(b.block_type(), "collection_view_page" | "collection_view")
                });
                let location = if is_db { Location::Db(target.clone()) } else { Location::Page(target.clone()) };
                s.open_location(location, tx.mods().cmd, tx);
            })
            .on_middle_press({
                let target = block_id.clone();
                move |s: &mut AppState, tx| {
                    let is_db = s.records.block(&target).is_some_and(|b| {
                        matches!(b.block_type(), "collection_view_page" | "collection_view")
                    });
                    let location = if is_db { Location::Db(target.clone()) } else { Location::Page(target.clone()) };
                    s.open_location_background(location, tx);
                }
            })
            .child(
                text(title)
                    .font(if active { T::CHROME_MEDIUM } else { T::CHROME })
                    .color(if active { pal.text } else { pal.text_muted })
                    .truncate()
                    .shrink()
                    .min_w(0.0),
            ),
        );
    }
    crumbs
}

fn slash(pal: &Pal) -> El {
    // Equal breathing room on both sides of the separator (items already carry 6pt padding).
    text("/").font(T::CHROME).color(pal.text_faint).px(4.0)
}

/// What the sync indicator shows: one icon-only state, no text.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SyncShown {
    Synced,
    Syncing,
    Offline,
    LoggedOut,
    Error,
}

/// Whether the active page is loading content it does not have yet. Background checks
/// (polls, stale-while-revalidate reloads) keep a complete page visually synced.
pub(crate) fn sync_syncing(s: &AppState) -> bool {
    let Some(entry) = s.tabs.active_tab().and_then(|tab| tab.current()) else {
        return false;
    };
    let id = entry.location.page_id();
    if s.records.get("block", id).is_none() {
        return false;
    }
    let incomplete = crate::sidebar_tree::needs_fetch(&s.records, id)
        || crate::sidebar_tree::page_tree_incomplete(&s.records, id);
    s.sync.jobs.values().any(|job| match job {
        crate::sync::JobKind::RebuildPage(page) => page == id,
        crate::sync::JobKind::LoadPage(page) => page == id && incomplete,
        crate::sync::JobKind::QueryDb { block_id, .. } => block_id == id,
        _ => false,
    })
}

fn sync_shown(s: &AppState) -> SyncShown {
    if s.wq.is_read_only() {
        SyncShown::Error
    } else if s.wq.needs_login() {
        SyncShown::LoggedOut
    } else if s.wq.is_offline() {
        SyncShown::Offline
    } else if s.wq.pending > 0 || sync_syncing(s) {
        SyncShown::Syncing
    } else {
        SyncShown::Synced
    }
}

/// Every icon in the page header (sync state, link, open, favorite, more): one size, and
/// `pal.text_muted` unless the state itself is the message (error red, favorited gold).
const HEADER_ICON: f32 = 16.0;

thread_local! {
    /// How often "Copy link" was pressed: each press replays the link → check flash under a
    /// fresh key.
    static LINK_COPIES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The check fades and pops in, holds, then fades back out.
static COPIED_CHECK: [rune::Beat; 4] = [
    rune::Beat::new(0.0).opacity(0.0).scale(0.7),
    rune::Beat::new(0.2).opacity(1.0).scale(1.0).easing(rune::Easing::EASE_OUT),
    rune::Beat::new(1.4).opacity(1.0).scale(1.0),
    rune::Beat::new(1.7).opacity(0.0).scale(1.0).easing(rune::Easing::EASE_IN_OUT),
];

/// The link icon makes way for the check and comes back after it.
static COPIED_LINK: [rune::Beat; 4] = [
    rune::Beat::new(0.0).opacity(1.0),
    rune::Beat::new(0.15).opacity(0.0).easing(rune::Easing::EASE_OUT),
    rune::Beat::new(1.45).opacity(0.0),
    rune::Beat::new(1.75).opacity(1.0).easing(rune::Easing::EASE_IN_OUT),
];

/// The "Copy link" glyph: the link icon, cross-fading to a check for a moment after a copy.
fn copy_link_glyph(pal: &'static Pal) -> El {
    let copies = LINK_COPIES.with(|c| c.get());
    let layer = |key: &str| {
        row().key(format!("{key}-{copies}")).absolute(0.0, 0.0).size(HEADER_ICON, HEADER_ICON).center()
    };
    let mut link = layer("copy-link-icon").child(icons::ic(&icons::LINK, HEADER_ICON, pal.text_muted));
    let mut check = layer("copy-link-check").child(icons::ic(&icons::CHECK, HEADER_ICON, pal.text_muted));
    if copies == 0 {
        check = check.opacity(0.0);
    } else {
        link = link.sequence(rune::Sequence::new(&COPIED_LINK));
        check = check.sequence(rune::Sequence::new(&COPIED_CHECK));
    }
    row().key("copy-link-glyph").size(HEADER_ICON, HEADER_ICON).inert().child(link).child(check)
}
/// The single sync indicator in the page header: saving, the 5 s page poll and every other
/// state share this one icon button; a click opens the details.
fn sync_button(s: &AppState, pal: &'static Pal) -> El {
    let shown = sync_shown(s);
    let glyph = match shown {
        SyncShown::Syncing => crate::loading::spinner(HEADER_ICON, pal.text_muted),
        SyncShown::Synced => icons::ic(&icons::CIRCLE_CHECK, HEADER_ICON, pal.text_muted),
        SyncShown::Offline => icons::ic(&icons::WIFI_OFF, HEADER_ICON, pal.text_muted),
        SyncShown::LoggedOut => icons::ic(&icons::LOCK, HEADER_ICON, pal.text_muted),
        SyncShown::Error => icons::ic(&icons::CIRCLE_ALERT, HEADER_ICON, pal.notion_color("red")),
    };
    // Synced ⇄ syncing cross-fade (see sync_fade).
    let glyph = match shown {
        SyncShown::Synced | SyncShown::Syncing => sync_fade(shown == SyncShown::Syncing, s.remote_updates, pal),
        _ => glyph,
    };
    let glyph_key = match shown {
        SyncShown::Synced | SyncShown::Syncing => "sync-glyph-fade".to_owned(),
        other => format!("sync-glyph-{other:?}"),
    };
    row()
        .key("sync-status")
        .size(28.0, 28.0)
        .center()
        .radius(6.0)
        .hover_fill(pal.hover)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .role("button")
        .label(sync_title(s, shown))
        .no_window_drag()
        .cursor(rune::Cursor::Pointer)
        .on_press_tx(|s: &mut AppState, tx| {
            s.sync_info = !s.sync_info;
            tx.instant();
        })
        // Keyed by state so a change cross-fades in place.
        .child(row().key(glyph_key).size(HEADER_ICON, HEADER_ICON).center().child(glyph))
}

thread_local! {
    /// The spinner's and the check's opacity, whether the spinner turns (only while it
    /// shows or fades out), and when a fading-out spinner stops turning.
    static SYNC_FADE: (rune::Live<f32>, rune::Live<f32>, std::cell::Cell<bool>, std::cell::Cell<Option<f64>>) =
        (rune::Live::new(0.0), rune::Live::new(1.0), std::cell::Cell::new(false), std::cell::Cell::new(None));
}

/// How long the check and the spinner cross-fade.
const SYNC_FADE_SECS: f64 = 0.25;

/// Stops the spinner's rotation once it has faded out (no frames while hidden). Called from
/// the app's poll; returns true when the view must rebuild.
pub fn poll_sync_spinner(s: &AppState, now: f64, tx: &mut rune::Tx) -> bool {
    let syncing = s.phase == crate::state::Phase::Ready && sync_shown(s) == SyncShown::Syncing;
    SYNC_FADE.with(|(_, _, mounted, hide_at)| {
        if syncing || !mounted.get() {
            hide_at.set(None);
            return false;
        }
        match hide_at.get() {
            None => {
                hide_at.set(Some(now + SYNC_FADE_SECS));
                tx.wake_at(now + SYNC_FADE_SECS);
                false
            }
            Some(at) if now >= at => {
                mounted.set(false);
                hide_at.set(None);
                true
            }
            Some(at) => {
                tx.wake_at(at);
                false
            }
        }
    })
}

/// The check and the spinner on top of each other, cross-fading. Live opacities animate on
/// their own, also when the change comes from a poll (which would swap glyphs at once).
/// The pulse waits for the spinner → check cross-fade of the poll that brought the update.
const UPDATED_DELAY: f64 = SYNC_FADE_SECS;

/// An update from Notion landed: the check pops once…
static UPDATED_CHECK: [rune::Beat; 4] = [
    rune::Beat::new(0.0).scale(1.0),
    rune::Beat::new(0.14).scale(1.22).easing(rune::Easing::EASE_OUT),
    rune::Beat::new(0.42).scale(0.96).easing(rune::Easing::EASE_IN_OUT),
    rune::Beat::new(0.6).scale(1.0).easing(rune::Easing::EASE_IN_OUT),
];

/// …while a thin ring spreads from it and fades away.
static UPDATED_RING: [rune::Beat; 3] = [
    rune::Beat::new(0.0).opacity(0.0).scale(0.85),
    rune::Beat::new(0.1).opacity(0.55).scale(1.0).easing(rune::Easing::EASE_OUT),
    rune::Beat::new(0.75).opacity(0.0).scale(1.7).easing(rune::Easing::EASE_OUT),
];

fn sync_fade(syncing: bool, updates: u32, pal: &'static Pal) -> El {
    let curve = || rune::Curve::tween(SYNC_FADE_SECS as f32, rune::Easing::EASE_IN_OUT);
    let (spinner_opacity, check_opacity, mounted) = SYNC_FADE.with(|(spinner, check, mounted, _)| {
        spinner.set(if syncing { 1.0 } else { 0.0 });
        check.set(if syncing { 0.0 } else { 1.0 });
        if syncing {
            mounted.set(true);
        }
        (spinner.smooth_with(curve()), check.smooth_with(curve()), mounted.get())
    });
    rune::row()
        .key("sync-fade")
        .size(HEADER_ICON, HEADER_ICON)
        .role(if syncing { "progressbar" } else { "img" })
        .label(if syncing { "Syncing" } else { "Synced" })
        .child(updated_ring(updates, pal))
        .child(
            rune::row().key("sync-fade-check").absolute(0.0, 0.0).size(HEADER_ICON, HEADER_ICON).center()
                .live_opacity(check_opacity)
                .child(updated_pulse(updates, icons::ic(&icons::CIRCLE_CHECK, HEADER_ICON, pal.text_muted))),
        )
        // Always mounted, so its opacity fades in too; it only turns while visible.
        .child(
            rune::row().key("sync-fade-spinner").absolute(0.0, 0.0).size(HEADER_ICON, HEADER_ICON).center()
                .live_opacity(spinner_opacity)
                .child(crate::loading::spinner_turning(HEADER_ICON, pal.text_muted, mounted)),
        )
}

/// The check, replaying its pop under a fresh key for every update from Notion.
fn updated_pulse(updates: u32, check: El) -> El {
    let pulse = rune::row().key(format!("sync-updated-check-{updates}")).size(HEADER_ICON, HEADER_ICON).center().child(check);
    if updates == 0 { pulse } else { pulse.sequence(rune::Sequence::new(&UPDATED_CHECK).delay(UPDATED_DELAY)) }
}

/// The ring behind the check (invisible until the first update).
fn updated_ring(updates: u32, pal: &'static Pal) -> El {
    let ring = rune::row().key(format!("sync-updated-ring-{updates}")).absolute(0.0, 0.0)
        .size(HEADER_ICON, HEADER_ICON).radius(HEADER_ICON / 2.0).border(icons::STROKE_PT, pal.text_muted).inert();
    if updates == 0 { ring.opacity(0.0) } else { ring.sequence(rune::Sequence::new(&UPDATED_RING).delay(UPDATED_DELAY)) }
}

fn sync_title(s: &AppState, shown: SyncShown) -> String {
    match shown {
        SyncShown::Synced => "All changes synced".into(),
        SyncShown::Syncing if s.wq.pending > 0 => format!("Syncing {} change{}…", s.wq.pending, if s.wq.pending == 1 { "" } else { "s" }),
        SyncShown::Syncing => "Checking for updates…".into(),
        SyncShown::Offline => "Offline".into(),
        SyncShown::LoggedOut => "Logged out".into(),
        SyncShown::Error => "Sync paused".into(),
    }
}

fn ago(at: std::time::SystemTime) -> String {
    let secs = at.elapsed().map(|d| d.as_secs()).unwrap_or(0);
    match secs {
        0..=9 => "just now".into(),
        10..=59 => format!("{secs} s ago"),
        60..=3599 => format!("{} min ago", secs / 60),
        _ => format!("{} h ago", secs / 3600),
    }
}

/// Details behind the sync indicator: the state with when it last synced, one short
/// line, and the cache rebuild below a hairline.
fn sync_info(s: &AppState, pal: &'static Pal) -> El {
    let shown = sync_shown(s);
    let pending = s.wq.pending;
    let changes = format!("{pending} change{}", if pending == 1 { "" } else { "s" });
    let detail: String = match shown {
        SyncShown::Synced => "Everything is saved to Notion.".into(),
        SyncShown::Syncing if pending > 0 => format!("{changes} waiting to be saved."),
        SyncShown::Syncing => "Looking for changes from Notion.".into(),
        SyncShown::Offline if pending > 0 => format!("{changes} will be saved once you're online."),
        SyncShown::Offline => "No connection to Notion.".into(),
        SyncShown::LoggedOut => "Log in again. Your changes are kept.".into(),
        SyncShown::Error => "Paused after errors. Your changes are kept.".into(),
    };
    let header = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(text(sync_title(s, shown)).font(T::CHROME_MEDIUM).color(pal.text).truncate().grow(1.0).shrink().min_w(0.0))
        .children(s.last_synced_at.map(|at| {
            text(ago(at)).font(T::CHROME_SMALL).color(pal.text_faint).help("Last synced")
        }));
    let body = col()
        .w(SYNC_INFO_W)
        .gap(4.0)
        .px(12.0)
        .pt(12.0)
        .pb(10.0)
        .child(header)
        .child(text(detail).font(T::CHROME_SMALL).color(pal.text_muted).wrap());
    widgets::popover(pal).key("sync-info").child(body).child(rebuild_button(s, pal))
}

const SYNC_INFO_W: f32 = 248.0;

/// Reloads the open page and all its subpages from Notion, replacing the local cache.
fn rebuild_button(s: &AppState, pal: &'static Pal) -> El {
    let running = s.rebuild.as_ref();
    let label = match running {
        Some(r) => format!("Rebuilding… {} of {}", r.done + r.failed, r.seen.len()),
        None => "Rebuild cache".into(),
    };
    let icon = match running {
        Some(_) => crate::loading::spinner(14.0, pal.text_faint),
        None => icons::ic(&icons::REFRESH_CW, 14.0, pal.text_muted),
    };
    let mut button = row()
        .key("rebuild-cache")
        .role("button")
        .label(label.clone())
        .w_full()
        .h(30.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .child(row().size(16.0, 16.0).center().child(icon))
        .child(text(label).font(T::CHROME).color(if running.is_some() { pal.text_muted } else { pal.text }).truncate().grow(1.0).shrink().min_w(0.0));
    if running.is_none() {
        button = button
            .help("Reload this page and its subpages from Notion")
            .hover_fill(pal.hover)
            .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
            .focusable(true)
            .press_on_return()
            .cursor(rune::Cursor::Pointer)
            .on_press_tx(|s: &mut AppState, tx| s.start_rebuild(tx));
    }
    col()
        .w(SYNC_INFO_W)
        .px(4.0)
        .pb(4.0)
        .gap(4.0)
        .child(row().w_full().h(1.0).fill(pal.border))
        .child(button)
}


fn toast_stack(s: &AppState, pal: &'static Pal) -> El {
    let mut stack = col()
        .key("toast-stack")
        .w(360.0)
        .gap(8.0)
        .pin(None, None, Some(18.0), Some(18.0));
    for toast in s.toasts.active().iter().rev() {
        let id = toast.id;
        let action = toast.action.as_ref().map(|(label, toast_action)| {
            let action = toast_action.clone();
            row()
                .h(24.0)
                .px(8.0)
                .center_y()
                .radius(5.0)
                .hover_fill(pal.hover)
                .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
                .role("button")
                .label(label.clone())
                .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut AppState, tx| {
                    s.toasts.dismiss(id);
                    match &action {
                        crate::toasts::ToastAction::UndoArchive { ops } => {
                            s.undo_archive(ops.clone(), tx);
                        }
                        crate::toasts::ToastAction::Report(report) => {
                            let _ = tx.open_url(&report.url());
                            tx.instant();
                        }
                    }
                })
                .child(text(label.clone()).font(T::CHROME_SMALL).color(pal.text))
        });
        let close = widgets::icon_button(
            pal,
            "Dismiss",
            icons::ic(&icons::X, 13.0, pal.text_faint),
            move |s: &mut AppState, tx| {
                s.toasts.dismiss(id);
                tx.instant();
            },
        )
        .size(22.0, 22.0);
        let controls = row().gap(3.0).center_y().children(action).child(close);
        stack = stack.child(widgets::toast(pal, &toast.message, Some(controls)).w_full());
    }
    stack
}
