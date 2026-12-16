//! Page covers: the host hook behind `EditorHooks::cover` (Notion gallery paths resolved to
//! notion.so, attachments and other URLs through the shared disk cache) and offline scenes.
use crate::state::AppState;
use notion_editor::{COVER_GALLERY_OWNER, COVER_THUMB_SIDE, GalleryItem, HostImage};
use rune::Tx;

/// Notion's own image paths (`/images/page-cover/…`) live on notion.so; uploaded attachments
/// and absolute URLs pass through. Mirrors the database gallery's cover resolution.
pub(crate) fn normalize_cover_source(source: &str) -> Option<String> {
    let source = source.trim();
    if source.is_empty() {
        return None;
    }
    if source.starts_with("https://") || source.starts_with("http://") || source.starts_with("attachment:") {
        Some(source.to_owned())
    } else if source.starts_with('/') {
        Some(format!("https://www.notion.so{source}"))
    } else {
        None
    }
}

/// The cache owner for a cover source: the page itself, or one stable key per gallery
/// thumbnail so a thumbnail's disk entry replaces only its own older copy.
pub(crate) fn cover_owner(owner: &str, source: &str) -> String {
    if owner == COVER_GALLERY_OWNER {
        let hash = blake3::hash(source.as_bytes()).to_hex();
        format!("gallery-{}", &hash[..16])
    } else {
        owner.to_owned()
    }
}

/// The editor's cover hook: the page's cover or a gallery thumbnail, cached on disk under
/// `cover-<owner>@<source hash>` (app/src/image_blocks.rs).
pub fn editor_cover(s: &AppState, owner: &str, source: &str, side: f32) -> HostImage {
    let Some(source) = normalize_cover_source(source) else {
        return HostImage::Failed;
    };
    let owner = cover_owner(owner, &source);
    s.images.cover_picture(s, &owner, &source, side)
}

/// The app flow for a chosen cover file: upload it with the page block as the record, like
/// Notion; the completion replaces `page_cover` and resets the position to 0.5.
impl AppState {
    pub(crate) fn upload_cover(&mut self, page_id: String, path: std::path::PathBuf, tx: &mut Tx) {
        self.upload_attachment(page_id, path, tx);
    }
}

/// Sets a page's cover (with its position) as an undoable edit and notifies the editor.
pub(crate) fn commit_cover(
    s: &mut AppState,
    page_id: &str,
    action: notion_model::Result<notion_model::Action>,
    tx: &mut Tx,
) {
    match action {
        Ok(action) => {
            if let Err(e) = s.apply_action(&action, tx) {
                s.error("Cover", e.to_string(), tx);
            }
            s.blocks_changed(&[page_id.to_owned()]);
        }
        Err(e) => s.error("Cover", e.to_string(), tx),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image_blocks::{cover_disk_key, cover_disk_prefix};

    #[test]
    fn resolves_gallery_paths_and_passes_other_sources_through() {
        assert_eq!(
            normalize_cover_source(" /images/page-cover/gradients_2.png ").as_deref(),
            Some("https://www.notion.so/images/page-cover/gradients_2.png")
        );
        assert_eq!(
            normalize_cover_source("attachment:file-1:Cover.png").as_deref(),
            Some("attachment:file-1:Cover.png")
        );
        assert_eq!(
            normalize_cover_source("https://example.com/a.jpg").as_deref(),
            Some("https://example.com/a.jpg")
        );
        assert_eq!(normalize_cover_source(""), None);
        assert_eq!(normalize_cover_source("relative.png"), None);
    }

    #[test]
    fn cover_cache_keys_ignore_signatures_and_separate_pages_and_thumbnails() {
        let a = "https://prod-files-secure.s3.us-west-2.amazonaws.com/s/f/shot.png?X-Amz-Signature=aaa";
        let b = "https://prod-files-secure.s3.us-west-2.amazonaws.com/s/f/shot.png?X-Amz-Signature=bbb";
        assert_eq!(cover_disk_key("page-1", a), cover_disk_key("page-1", b));
        assert!(cover_disk_key("page-1", a).starts_with(&cover_disk_prefix("page-1")));
        assert_ne!(cover_disk_key("page-1", a), cover_disk_key("page-2", a));
        assert_eq!(
            cover_disk_key("page-1", "attachment:f1:a.png"),
            cover_disk_key("page-1", "attachment:f1:renamed.png")
        );
        // Gallery thumbnails get one owner per Notion path, and none replaces another.
        let one = cover_owner(COVER_GALLERY_OWNER, "https://www.notion.so/images/page-cover/webb1.jpg");
        let two = cover_owner(COVER_GALLERY_OWNER, "https://www.notion.so/images/page-cover/webb2.jpg");
        assert_ne!(one, two);
        assert!(one.starts_with("gallery-"));
        assert_eq!(cover_owner("page-1", "https://example.com/a.png"), "page-1");
    }

    #[test]
    fn hook_serves_fixtures_and_caches_the_decoded_picture() {
        let s = AppState::default();
        let source = "/images/page-cover/gradients_2.png";
        let normalized = normalize_cover_source(source).unwrap();
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="160" height="90"><rect width="160" height="90" fill="#477adc"/></svg>"##;
        s.images.fixture_cover("page-1", &normalized, svg, &[1280.0]);
        let first = editor_cover(&s, "page-1", source, 1280.0);
        assert!(matches!(first, HostImage::Ready(_)), "fixture cover decodes offline");
        let again = editor_cover(&s, "page-1", source, 1280.0);
        let (HostImage::Ready(a), HostImage::Ready(b)) = (first, again) else { unreachable!() };
        assert_eq!(format!("{:?}", a.id()), format!("{:?}", b.id()), "the decoded picture is reused from the cache");
        // Unknown sources fail cleanly instead of fetching.
        assert!(matches!(editor_cover(&s, "page-1", "relative.png", 1280.0), HostImage::Failed));
        // Gallery thumbnails are cached under their own owner.
        let path = "/images/page-cover/solid_red.png";
        let url = normalize_cover_source(path).unwrap();
        let owner = cover_owner(COVER_GALLERY_OWNER, &url);
        s.images.fixture_cover(&owner, &url, svg, &[COVER_THUMB_SIDE]);
        assert!(matches!(editor_cover(&s, COVER_GALLERY_OWNER, path, COVER_THUMB_SIDE), HostImage::Ready(_)));
    }
}

/// Headless scenes for the page cover: `cover`, `cover-hover`, `cover-picker`,
/// `cover-reposition` and `cover-add`.
pub mod scene {
    use super::*;
    use crate::tabs::Location;
    use serde_json::json;

    const PAGE: &str = "cover-page";
    const HERO: &str = "/images/page-cover/webb1.jpg";
    const SIDES: &[f32] = &[256.0, 512.0, 768.0, 1024.0, 1280.0, 1440.0];

    fn hash(path: &str) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        path.hash(&mut h);
        h.finish()
    }

    fn colors(item: &GalleryItem) -> (&'static str, &'static str) {
        match item.path {
            "/images/page-cover/solid_red.png" => ("#e05a4f", "#e05a4f"),
            "/images/page-cover/solid_yellow.png" => ("#f2c55c", "#f2c55c"),
            "/images/page-cover/solid_blue.png" => ("#4d8fd6", "#4d8fd6"),
            "/images/page-cover/solid_beige.png" => ("#e6dcc6", "#e6dcc6"),
            "/images/page-cover/gradients_8.png" => ("#f6d365", "#fda085"),
            "/images/page-cover/gradients_4.png" => ("#a1c4fd", "#c2e9fb"),
            "/images/page-cover/gradients_2.png" => ("#f3d1c4", "#d98e73"),
            "/images/page-cover/gradients_11.jpg" => ("#ffecd2", "#fcb69f"),
            "/images/page-cover/gradients_10.jpg" => ("#d4fc79", "#96e6a1"),
            "/images/page-cover/gradients_5.png" => ("#84fab0", "#8fd3f4"),
            "/images/page-cover/gradients_3.png" => ("#fccb90", "#e5989b"),
            _ => {
                let n = hash(item.path) as usize;
                match item.section {
                    "Texturelabs" => {
                        const P: &[(&str, &str)] = &[
                            ("#8fa3a6", "#5c6f72"),
                            ("#7d8f6a", "#4f5d3f"),
                            ("#6f9b9c", "#3f686a"),
                            ("#c4d2d0", "#93a9a7"),
                            ("#b9a489", "#8a7559"),
                            ("#b5c7c9", "#7d9799"),
                            ("#9a7d63", "#6b5442"),
                            ("#a98363", "#7a5a42"),
                            ("#aac3cf", "#7f9ba8"),
                            ("#b7b3ac", "#8c8881"),
                            ("#5b514a", "#35302c"),
                            ("#9bb0c4", "#6f879c"),
                        ];
                        P[n % P.len()]
                    }
                    "NASA / Webb" => {
                        const P: &[(&str, &str)] = &[
                            ("#0b1f3a", "#1d5670"),
                            ("#0a1a2e", "#20505f"),
                            ("#121a33", "#33527a"),
                            ("#0b2338", "#1b5a66"),
                            ("#0d2c4f", "#3d7ea6"),
                            ("#1a1330", "#4a3b6b"),
                            ("#10233f", "#2f5f7a"),
                            ("#0e2440", "#3f6a8c"),
                        ];
                        P[n % P.len()]
                    }
                    "Museum" => {
                        const P: &[(&str, &str)] = &[
                            ("#7f8c6b", "#4d5a3c"),
                            ("#c9b48e", "#8a7450"),
                            ("#cbbf9f", "#8f8262"),
                            ("#b8a27c", "#7d6947"),
                            ("#d0c3a8", "#9a8b6c"),
                            ("#6f86a6", "#425a7a"),
                            ("#d4a96a", "#a47846"),
                            ("#a9b4a0", "#6f7d6c"),
                        ];
                        P[n % P.len()]
                    }
                    _ => ("#e9e4da", "#b9b3a6"),
                }
            }
        }
    }

    fn thumbnail_svg(item: &GalleryItem) -> String {
        let (a, b) = colors(item);
        let mut body = String::new();
        if a == b {
            body.push_str(&format!(
                r##"<rect width="480" height="256" fill="{a}"/>"##
            ));
        } else {
            body.push_str(&format!(
                r##"<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="{a}"/><stop offset="1" stop-color="{b}"/></linearGradient></defs><rect width="480" height="256" fill="url(#g)"/>"##
            ));
            let n = hash(item.path);
            if item.section == "NASA / Webb" {
                for i in 0..18u64 {
                    let x = (n ^ (i * 0x9E37_79B9)) % 460 + 10;
                    let y = (n.wrapping_mul(i + 3) >> 8) % 236 + 10;
                    let r = 1 + (i % 3) as u32 / 2;
                    body.push_str(&format!(
                        r##"<circle cx="{x}" cy="{y}" r="{r}" fill="#ffffff" fill-opacity="0.7"/>"##
                    ));
                }
                let cx = 120 + (n % 240) as u32;
                let cy = 80 + ((n >> 12) % 100) as u32;
                body.push_str(&format!(
                    r##"<circle cx="{cx}" cy="{cy}" r="52" fill="#ffd9a0" fill-opacity="0.28"/>"##
                ));
            } else {
                let cx = 90 + (n % 140) as u32;
                body.push_str(&format!(
                    r##"<circle cx="{cx}" cy="220" r="150" fill="#ffffff" fill-opacity="0.12"/>"##
                ));
            }
        }
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="480" height="256" viewBox="0 0 480 256">{body}</svg>"##
        )
    }

    /// The offline hero picture for `webb1`: a deep blue-teal nebula with warm glow and stars.
    fn hero_svg() -> String {
        let mut stars = String::new();
        let mut x = 0x2545F4914F6CDD1Du64;
        let mut next = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        for i in 0..90 {
            let sx = next() % 1600;
            let sy = next() % 900;
            let r = 1 + (i % 3);
            let opacity = 0.35 + ((next() % 50) as f32) / 100.0;
            stars.push_str(&format!(
                r##"<circle cx="{sx}" cy="{sy}" r="{r}" fill="#ffffff" fill-opacity="{opacity:.2}"/>"##
            ));
        }
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="1600" height="900" viewBox="0 0 1600 900"><defs><linearGradient id="bg" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#081a30"/><stop offset="0.55" stop-color="#123b54"/><stop offset="1" stop-color="#275f6b"/></linearGradient><radialGradient id="warm" cx="0.68" cy="0.38" r="0.52"><stop offset="0" stop-color="#ffd9a0" stop-opacity="0.9"/><stop offset="0.45" stop-color="#f0926e" stop-opacity="0.42"/><stop offset="1" stop-color="#f0926e" stop-opacity="0"/></radialGradient><radialGradient id="cool" cx="0.24" cy="0.76" r="0.5"><stop offset="0" stop-color="#7fd4d0" stop-opacity="0.5"/><stop offset="1" stop-color="#7fd4d0" stop-opacity="0"/></radialGradient></defs><rect width="1600" height="900" fill="url(#bg)"/><rect width="1600" height="900" fill="url(#cool)"/><rect width="1600" height="900" fill="url(#warm)"/><ellipse cx="1050" cy="330" rx="190" ry="110" fill="#ffe2b0" fill-opacity="0.34"/><ellipse cx="1090" cy="360" rx="90" ry="52" fill="#fff3d6" fill-opacity="0.5"/><path d="M0 700 C 320 610 640 680 960 610 C 1240 550 1440 620 1600 580 L 1600 900 L 0 900 Z" fill="#0a2238" fill-opacity="0.55"/><path d="M0 780 C 360 710 720 770 1080 710 C 1340 668 1500 720 1600 700 L 1600 900 L 0 900 Z" fill="#07182a" fill-opacity="0.7"/>{stars}</svg>"##
        )
    }

    fn install_fixtures(s: &mut AppState) {
        for item in notion_editor::COVER_GALLERY {
            let Some(url) = normalize_cover_source(item.path) else { continue };
            let owner = cover_owner(COVER_GALLERY_OWNER, &url);
            s.images.fixture_cover(&owner, &url, thumbnail_svg(item).as_bytes(), &[COVER_THUMB_SIDE]);
        }
        let hero = normalize_cover_source(HERO).unwrap();
        s.images.fixture_cover(PAGE, &hero, hero_svg().as_bytes(), SIDES);
    }

    fn text_block(id: &str, title: &str) -> (String, serde_json::Value) {
        (
            id.to_owned(),
            json!({"value": {"value": {
                "id": id, "type": "text", "version": 1, "alive": true, "space_id": "space-1",
                "parent_id": PAGE, "parent_table": "block", "properties": {"title": [[title]]},
            }}}),
        )
    }

    fn page_scene(s: &mut AppState, cover: Option<(&str, Option<f64>)>, icon: Option<&str>) {
        crate::scene::install_world(s);
        let mut format = json!({});
        if let Some(icon) = icon {
            format["page_icon"] = json!(icon);
        }
        if let Some((source, position)) = cover {
            format["page_cover"] = json!(source);
            if let Some(position) = position {
                format["page_cover_position"] = json!(position);
            }
        }
        let blocks = ["cover-text-1", "cover-text-2"];
        let mut records = serde_json::Map::new();
        records.insert(PAGE.into(), json!({"value": {"value": {
            "id": PAGE, "type": "page", "version": 1, "alive": true, "space_id": "space-1",
            "parent_id": "space-1", "parent_table": "space",
            "properties": {"title": [["Notes from the northern shore"]]},
            "content": blocks, "format": format,
        }}}));
        for (id, value) in [
            text_block("cover-text-1", "A quiet week by the water, with long mornings and very little on the schedule."),
            text_block("cover-text-2", "The light changes early here; the whole lake turns silver by seven."),
        ] {
            records.insert(id, value);
        }
        s.merge_records(&json!({"recordMap": {"block": records}}));
        install_fixtures(s);
        crate::flows::set_tab_location(s, Location::Page(PAGE.into()));
        s.flattened = crate::page_host::flattened_blocks(s);
    }

    fn with_editor(s: &mut AppState, f: impl FnOnce(&mut notion_editor::Editor)) {
        if let Some(tab) = s.tabs.active_tab_mut() {
            f(&mut tab.editor);
        }
    }

    /// A page with a gallery cover, an icon overlapping its bottom edge and a title.
    pub fn cover(s: &mut AppState) {
        page_scene(s, Some((HERO, Some(0.5))), Some("🏔️"));
    }

    /// The cover hovered: "Change cover" | "Reposition" at its top right.
    pub fn cover_hover(s: &mut AppState) {
        cover(s);
        with_editor(s, |e| e.cover_controls_for_scene());
    }

    /// The cover picker open on its Gallery tab, with offline thumbnails.
    pub fn cover_picker(s: &mut AppState) {
        cover(s);
        with_editor(s, |e| e.cover_picker_for_scene());
    }

    /// Reposition mode: the hint pill and "Save position" | "Cancel".
    pub fn cover_reposition(s: &mut AppState) {
        page_scene(s, Some((HERO, Some(0.42))), Some("🏔️"));
        with_editor(s, |e| e.cover_reposition_for_scene());
    }

    /// A page without a cover, hovering its title header: "Add icon" and "Add cover".
    pub fn cover_add(s: &mut AppState) {
        page_scene(s, None, None);
        with_editor(s, |e| e.header_controls_for_scene());
    }
}
