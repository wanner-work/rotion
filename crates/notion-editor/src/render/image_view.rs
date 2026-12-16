//! Image blocks: the picture from the host (`EditorHooks::image`) at Notion's size, its
//! caption, a click that opens it large and, on hover, handles left and right that resize it
//! (`format.block_width`) like Notion's, and its caption (a "Caption" button on hover, a click on
//! the caption edits it).
use super::*;
use crate::HostImage;
use notion_ui::icons;

/// Height per width while neither the block nor the picture tell (Notion's 16:9 placeholder).
const FALLBACK_ASPECT: f32 = 9.0 / 16.0;
/// Notion's image corner radius.
const RADIUS: f32 = 4.0;
/// Notion's caption text.
const CAPTION: rune::TextStyle = rune::TextStyle::new(14.0, 400.0).lh(20.0);
/// The narrowest an image is resized to.
const MIN_WIDTH: f32 = 64.0;

/// What an image block shows: where the picture comes from and how large Notion draws it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ImageBlock {
    /// `attachment:<file id>:<name>`, a Notion file URL or any image URL.
    pub source: String,
    /// `format.block_width` in points, when the image was resized.
    pub width: Option<f32>,
    /// `format.block_aspect_ratio`: height per width.
    pub aspect: Option<f32>,
    /// `format.block_full_width`: Notion's full page width (wider than the text column).
    pub full_width: bool,
    /// `format.block_page_width`: the text column's width.
    pub page_width: bool,
    /// `format.block_alignment`: `left`, `center` (default) or `right`.
    pub align: String,
    pub caption: String,
}
impl ImageBlock {
    pub(crate) fn of(block: notion_model::Block<'_>) -> Option<Self> {
        if block.block_type() != "image" {
            return None;
        }
        let format = block.format();
        let source = format["display_source"]
            .as_str()
            .or_else(|| block.properties()["source"][0][0].as_str())
            .filter(|s| !s.is_empty())?
            .to_owned();
        let positive = |v: &serde_json::Value| v.as_f64().map(|v| v as f32).filter(|v| v.is_finite() && *v > 0.0);
        let width = positive(&format["block_width"]);
        let height = positive(&format["block_height"]);
        let aspect = positive(&format["block_aspect_ratio"])
            .or_else(|| height.zip(width).map(|(h, w)| h / w));
        let caption = block.properties()["caption"]
            .as_array()
            .map(|parts| parts.iter().filter_map(|p| p[0].as_str()).collect::<String>())
            .unwrap_or_default();
        Some(Self {
            source,
            width,
            aspect,
            full_width: format["block_full_width"].as_bool() == Some(true),
            page_width: format["block_page_width"].as_bool() == Some(true),
            align: format["block_alignment"].as_str().unwrap_or("center").to_owned(),
            caption,
        })
    }
}

/// The picture's load state for a row's version (it redraws when the picture arrives).
pub(crate) fn state_key(picture: &HostImage) -> String {
    match picture {
        HostImage::Loading => "loading".into(),
        HostImage::Failed => "failed".into(),
        HostImage::Ready(image) => format!("{:?}{:?}", image.id(), image.size()),
    }
}

/// How close to the frame's width a resize drag must come before snapping to full width.
const SNAP_INSET: f32 = 8.0;

/// The space an image block has: its own available width, the frame it may overflow to,
/// and Notion's full page width (`block_full_width`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Space {
    /// The row's own available width: the text column, narrowed by columns, callout boxes,
    /// quotes and indentation. Nested images never exceed it.
    pub avail: f32,
    /// The widest a normal image may be: Notion's full page width (the editor viewport minus
    /// 96 pt side padding, like a full-width page) for a top-level page block, else the
    /// row's own available width.
    pub frame: f32,
    /// Notion's full page width (the editor viewport minus its side padding): a
    /// `block_full_width` image, and the snapped preview when a resize handle reaches the
    /// frame.
    pub full: f32,
    /// Whether this image sits directly on the page and may overflow the text column into
    /// the margins. Images inside columns, callouts, quotes, toggles, lists and synced
    /// blocks stay inside their own available width.
    pub overflow: bool,
}
impl Space {
    /// An image that may only use `avail` (nested, or a fallback without records).
    pub(crate) fn contained(avail: f32) -> Self {
        let avail = avail.max(0.0);
        Self { avail, frame: avail, full: avail, overflow: false }
    }
    /// The space of `r`'s image: `row_width` is the row's available width from the column
    /// model and callout boxes, `viewport_width` the editor viewport's width.
    pub(super) fn of(
        r: &Row,
        records: &notion_model::RecordMap,
        page_id: &str,
        row_width: f32,
        viewport_width: f32,
    ) -> Self {
        let indent = if r.box_end.is_some() {
            0.0
        } else {
            r.depth.saturating_sub(r.base) as f32 * M::LIST_INDENT
        };
        // A quote with children indents everything in it by its bar and padding; its
        // children are laid out in that narrower column (not part of the callout loss).
        let quote = quote_inset(records, &r.id, page_id);
        let avail = (row_width - indent - quote).max(0.0);
        let top_level = r.image.is_some()
            && records
                .block(&r.id)
                .is_some_and(|b| b.parent_id() == Some(page_id) && b.parent_table() == Some("block"));
        if top_level {
            // Notion's "wider than text column" and full-width images span a full-width page's
            // content area (viewport minus the 96 pt page padding on each side), not the
            // editor panel edge to edge.
            let page = page_frame(viewport_width, avail);
            Self { avail, frame: page, full: page, overflow: true }
        } else {
            Self::contained(avail)
        }
    }
    /// The width to decode the picture for: as wide as it is drawn, so a big image at 2×
    /// gets enough pixels without decoding for the whole window unnecessarily.
    pub(super) fn decode_width(&self, block: &ImageBlock) -> f32 {
        let width = if block.full_width {
            self.full
        } else if let Some(width) = block.width {
            width.min(self.frame)
        } else {
            self.avail
        };
        width.max(1.0)
    }
}
/// Notion's full page width: the editor viewport minus 96 pt padding on each side, never
/// narrower than the row's own available width.
fn page_frame(viewport_width: f32, avail: f32) -> f32 {
    (viewport_width.max(0.0) - M::SIDE_PADDING * 2.0).max(avail)
}

/// Horizontal inset added by enclosing quotes with children (bar plus gap to text).
fn quote_inset(records: &notion_model::RecordMap, id: &str, page_id: &str) -> f32 {
    let mut inset = 0.0;
    let mut at = records.block(id).and_then(|b| b.parent_id()).map(str::to_owned);
    for _ in 0..64 {
        let Some(parent) = at.take() else { break };
        if parent == page_id {
            break;
        }
        let Some(block) = records.block(&parent) else { break };
        if block.block_type() == "quote" && block.content_ids().next().is_some() {
            inset += M::QUOTE_BORDER + M::QUOTE_PADDING_LEFT;
        }
        at = block.parent_id().map(str::to_owned);
    }
    inset
}

/// The aspect (height per width) the frame is drawn at: the block's stored aspect first (so
/// Notion crops the picture to `format.block_aspect_ratio` / `block_height`), else the
/// decoded picture's natural one, else Notion's 16:9 placeholder.
fn aspect_of(block: &ImageBlock, natural: Option<[f32; 2]>) -> f32 {
    block
        .aspect
        .or_else(|| natural.filter(|[w, h]| *w > 0.0 && *h > 0.0).map(|[w, h]| h / w))
        .filter(|a| a.is_finite() && *a > 0.0)
        .unwrap_or(FALLBACK_ASPECT)
}

/// The drawn size: the block's width (else the picture's own, at most the column), and the
/// stored block aspect (else the picture's own).
pub(crate) fn frame_size(block: &ImageBlock, picture: &HostImage, space: Space) -> (f32, f32) {
    let natural = match picture {
        HostImage::Ready(image) => image.intrinsic_size().filter(|[w, h]| *w > 0.0 && *h > 0.0),
        _ => None,
    };
    let aspect = aspect_of(block, natural);
    let avail = space.avail.max(1.0);
    let frame = if space.overflow { space.frame.max(1.0) } else { avail };
    let width = if block.full_width {
        space.full.max(1.0)
    } else {
        let desired = if let Some(width) = block.width {
            width
        } else if block.page_width {
            avail
        } else {
            // Without a stored width Notion never lets the picture's own size overflow the column.
            natural.map(|[w, _]| w.min(avail)).unwrap_or(avail)
        };
        desired.clamp(1.0, frame)
    };
    (width.max(1.0).floor(), (width * aspect).max(1.0).round())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn view<S: 'static>(
    r: &Row,
    picture: &HostImage,
    resizing: Option<f32>,
    caption_edit: Option<&rune::TextEdit>,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    read_only: bool,
    space: Space,
) -> El {
    let Some(block) = r.image.as_ref() else { return el() };
    let (mut width, mut height) = frame_size(block, picture, space);
    if let Some(dragged) = resizing {
        height = (height * dragged / width.max(1.0)).round();
        width = dragged;
    }
    let id = r.id.clone();
    let open = move |s: &mut S| lens(s).editor.effects.push(EditorEffect::OpenImage { block_id: id.clone() });
    let radius = RADIUS;
    let mut frame = el()
        .key(format!("image-{}", r.id))
        .size(width, height)
        .radius(radius)
        .clip_soft(radius)
        .role("image")
        .label(if block.caption.is_empty() { "Image".to_owned() } else { block.caption.clone() });
    frame = match picture {
        HostImage::Ready(image) => frame
            .pixels_fit(image.pixels(), rune::SurfaceFit::Fill)
            .cursor(rune::Cursor::ZoomIn)
            .on_press(open)
            .hover_group_pointer()
            .children((!read_only).then(|| {
                // Alignment only applies while the image is narrower than the column; a wide
                // image is centred and grows on both sides.
                let narrow = width + 0.5 < space.avail;
                let factor = if narrow && (block.align == "left" || block.align == "right") { 1.0 } else { 2.0 };
                [false, true].map(|right| handle(&r.id, right, factor, width, height, space, resizing.is_some(), lens))
            }).into_iter().flatten())
            .children((!read_only && caption_edit.is_none() && block.caption.is_empty()).then(|| caption_button(&r.id, p, lens))),
        HostImage::Loading => frame.fill(p.hover).child(
            row().w_full().h_full().center().child(icons::ic(&icons::IMAGE, 22.0, p.text_faint)),
        ),
        HostImage::Failed => frame.fill(p.hover).child(
            col()
                .w_full()
                .h_full()
                .center()
                .gap(6.0)
                .child(icons::ic(&icons::IMAGE, 22.0, p.text_faint))
                .child(text("The image could not be loaded").font(T::CHROME_SMALL).color(p.text_muted)),
        ),
    };
    // The caption sits under the picture in the picture's own frame, so a full-width or
    // overflowing image's caption starts at the picture's left edge, like Notion's.
    let caption = if let Some(edit) = caption_edit {
        Some(caption_input(&r.id, edit, p, lens))
    } else if !block.caption.is_empty() {
        let mut caption = text(block.caption.clone())
            .key(format!("image-caption-text-{}", r.id))
            .font(CAPTION)
            .color(p.text_muted)
            .wrap()
            .w_full()
            .pt(6.0);
        if !read_only {
            let id = r.id.clone();
            caption = caption.cursor(rune::Cursor::Text).on_press_tx(move |s: &mut S, tx| start_caption(lens(s), &id, tx));
        }
        Some(caption)
    } else {
        None
    };
    let mut figure = col().w(width).child(frame);
    if let Some(caption) = caption {
        figure = figure.child(caption);
    }
    let placed = row().w_full().child(figure);
    match block.align.as_str() {
        "left" => placed,
        "right" => placed.justify_end(),
        _ => placed.justify_center(),
    }
}

/// A resize handle on the image's left or right edge: a small vertical pill shown on hover
/// (and while dragging). A centred image grows on both sides, so it changes by twice the drag.
#[allow(clippy::too_many_arguments)]
fn handle<S: 'static>(
    id: &str,
    right: bool,
    factor: f32,
    width: f32,
    height: f32,
    space: Space,
    dragging: bool,
    lens: fn(&mut S) -> EditorMut<'_>,
) -> El {
    let pill = el()
        .size(6.0, (height * 0.4).clamp(16.0, 48.0))
        .radius(3.0)
        .fill(rune::Color::BLACK.alpha(0.55))
        .border(1.0, rune::Color::WHITE.alpha(0.9))
        .group_opacity(if dragging { 1.0 } else { 0.0 }, 1.0);
    let edge = row()
        .key(format!("image-resize-{}-{}", if right { "right" } else { "left" }, id))
        .w(16.0)
        .h(height)
        .center()
        .child(pill)
        .cursor(rune::Cursor::ResizeColumn)
        .drag_threshold(0.0);
    let edge = if right { edge.pin(None, Some(0.0), Some(0.0), None) } else { edge.pin(Some(0.0), Some(0.0), None, None) };
    let id = id.to_owned();
    let sign = if right { factor } else { -factor };
    edge.on_drag(move |s: &mut S, ev, tx| {
        let mut state = lens(s);
        let start = match &state.editor.image_resize {
            Some((block, start, _)) if *block == id => *start,
            _ => width,
        };
        let max_width = if space.overflow { space.frame } else { space.avail }.max(1.0);
        let min_width = MIN_WIDTH.min(max_width);
        let raw = start + ev.dx * sign;
        // Reaching the frame edge snaps a top-level image to full page width, like Notion's
        // resize handles.
        let snapped = space.overflow && raw >= space.frame - SNAP_INSET;
        let dragged = if snapped {
            space.full.max(1.0)
        } else {
            raw.clamp(min_width, max_width).round()
        };
        match ev.phase {
            rune::Phase::Down => state.editor.image_resize = Some((id.clone(), width, width)),
            rune::Phase::Move => state.editor.image_resize = Some((id.clone(), start, dragged)),
            rune::Phase::Up => {
                state.editor.image_resize = None;
                if !ev.cancelled() && (dragged - start).abs() > 1.0 {
                    let full = space.overflow && dragged >= space.full - 0.5;
                    let action = if full {
                        notion_model::actions::set_image_full_width(state.records, &state.env.ctx, &id, dragged as f64)
                    } else {
                        notion_model::actions::set_image_width(state.records, &state.env.ctx, &id, dragged as f64)
                    };
                    match action {
                        Ok(action) => {
                            crate::input::apply(&mut state, action, true, tx.clock());
                        }
                        Err(e) => state.editor.effects.push(EditorEffect::Toast(e.to_string())),
                    }
                }
            }
        }
        tx.instant();
    })
}

/// The hover button that adds a caption (top right of the picture).
fn caption_button<S: 'static>(id: &str, p: &Pal, lens: fn(&mut S) -> EditorMut<'_>) -> El {
    let block = id.to_owned();
    row()
        .key(format!("image-caption-button-{id}"))
        .pin(None, Some(8.0), Some(8.0), None)
        .h(26.0)
        .px(8.0)
        .gap(5.0)
        .center_y()
        .radius(6.0)
        .fill(p.bg.alpha(0.94))
        .border(1.0, p.border)
        .shadow(2.0, 8.0, rune::Color::BLACK.alpha(0.12))
        .group_opacity(0.0, 1.0)
        .hover_fill(p.hover)
        .cursor(rune::Cursor::Pointer)
        .role("button")
        .label("Add a caption")
        .child(notion_ui::icons::ic(&notion_ui::icons::TYPE, 13.0, p.text_muted))
        .child(text("Caption").font(T::CHROME_SMALL).color(p.text_muted))
        .on_press_tx(move |s: &mut S, tx| start_caption(lens(s), &block, tx))
}

/// Opens the caption field of an image block with its current caption.
fn start_caption(state: EditorMut<'_>, id: &str, tx: &mut rune::Tx) {
    if state.env.read_only {
        return;
    }
    let current = state
        .records
        .block(id)
        .and_then(|b| b.properties()["caption"].as_array().map(|parts| parts.iter().filter_map(|p| p[0].as_str()).collect::<String>()))
        .unwrap_or_default();
    let mut edit = rune::TextEdit::new(current);
    edit.anchor = edit.text.len();
    edit.focus = edit.text.len();
    state.editor.image_caption = Some((id.to_owned(), edit));
    tx.focus(format!("image-caption-{id}"), false);
    tx.instant();
}

/// Saves the caption being edited when it changed (an empty one removes it) and closes the field.
pub(crate) fn commit_caption(mut state: EditorMut<'_>, now: f64) {
    let Some((id, edit)) = state.editor.image_caption.take() else { return };
    let text = edit.text.trim().to_owned();
    let current = state
        .records
        .block(&id)
        .and_then(|b| b.properties()["caption"].as_array().map(|parts| parts.iter().filter_map(|p| p[0].as_str()).collect::<String>()))
        .unwrap_or_default();
    if text == current {
        return;
    }
    match notion_model::actions::set_image_caption(state.records, &state.env.ctx, &id, &text) {
        Ok(action) => {
            crate::input::apply(&mut state, action, true, now);
        }
        Err(e) => state.editor.effects.push(EditorEffect::Toast(e.to_string())),
    }
}

/// The caption field under the picture: Enter or leaving it saves, Esc cancels.
fn caption_input<S: 'static>(id: &str, edit: &rune::TextEdit, p: &Pal, lens: fn(&mut S) -> EditorMut<'_>) -> El {
    rune::text_input(edit, CAPTION)
        .key(format!("image-caption-{id}"))
        .label("Caption")
        .single_line()
        .w_full()
        .mt(6.0)
        .color(p.text_muted)
        .placeholder("Write a caption…", p.text_faint)
        .caret(p.caret, p.text_selection)
        .on_edit(move |s: &mut S| &mut lens(s).editor.image_caption.as_mut().expect("caption being edited").1)
        .on_input_change(|_: &mut S, tx| tx.instant())
        .on_input_key(move |s: &mut S, ev, tx| match ev.key {
            rune::Key::Enter => {
                commit_caption(lens(s), tx.clock());
                let page = lens(s).editor.page_id().to_owned();
                tx.focus(format!("editor-scroll-{page}"), false);
                tx.instant();
                true
            }
            rune::Key::Escape => {
                lens(s).editor.image_caption = None;
                let page = lens(s).editor.page_id().to_owned();
                tx.focus(format!("editor-scroll-{page}"), false);
                tx.instant();
                true
            }
            _ => false,
        })
        .on_focus_change(move |s: &mut S, focused, tx| {
            if !focused {
                commit_caption(lens(s), tx.clock());
                tx.instant();
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(width: Option<f32>, page_width: bool, full_width: bool) -> ImageBlock {
        ImageBlock {
            source: "attachment:file:pic.png".into(),
            width,
            aspect: Some(0.5625),
            full_width,
            page_width,
            align: "center".into(),
            caption: String::new(),
        }
    }

    #[test]
    fn frame_size_respects_block_width_and_caps_to_the_frame() {
        // Viewport 1182: Notion's full page width is 1182 - 2 * 96 = 990, text column 708.
        let top = Space { avail: 708.0, frame: 990.0, full: 990.0, overflow: true };
        // Narrower than the column: its own block_width, not the column's.
        assert_eq!(frame_size(&block(Some(300.0), false, false), &HostImage::Loading, top), (300.0, 169.0));
        // Wider than the column: drawn at block_width, overflowing both margins.
        assert_eq!(frame_size(&block(Some(750.0), false, false), &HostImage::Loading, top), (750.0, 422.0));
        // Clamped to Notion's page width (990 pt at this viewport).
        assert_eq!(frame_size(&block(Some(2000.0), false, false), &HostImage::Loading, top), (990.0, 557.0));
        // No block_width: the picture's width, else the column.
        assert_eq!(frame_size(&block(None, false, false), &HostImage::Loading, top), (708.0, 398.0));
    }

    #[test]
    fn frame_size_full_width_and_page_width() {
        let top = Space { avail: 708.0, frame: 990.0, full: 990.0, overflow: true };
        // block_full_width: Notion's full page width (990 pt), height = width * stored aspect.
        let full = frame_size(&block(Some(400.0), false, true), &HostImage::Loading, top);
        assert_eq!(full, (990.0, 557.0));
        // block_page_width (no block_width): the text column.
        assert_eq!(frame_size(&block(None, true, false), &HostImage::Loading, top), (708.0, 398.0));
        // An explicit block_width still wins when only page_width is set.
        assert_eq!(frame_size(&block(Some(420.0), true, false), &HostImage::Loading, top), (420.0, 236.0));
        // The full-width space is viewport minus Notion's 96 pt padding per side.
        assert_eq!(page_frame(1182.0, 708.0), 990.0);
        assert_eq!(page_frame(500.0, 308.0), 308.0);
    }

    #[test]
    fn frame_size_inside_callout_or_column_never_overflows() {
        // A callout's own available width (708 column minus box padding and icon).
        let callout = Space::contained(620.0);
        assert!(!callout.overflow);
        assert_eq!(frame_size(&block(Some(1100.0), false, false), &HostImage::Loading, callout), (620.0, 349.0));
        // Full width or page width inside a callout also stays within its box.
        assert_eq!(frame_size(&block(None, false, true), &HostImage::Loading, callout), (620.0, 349.0));
        assert_eq!(frame_size(&block(None, true, false), &HostImage::Loading, callout), (620.0, 349.0));
        // A narrow image keeps its own width inside the callout.
        assert_eq!(frame_size(&block(Some(200.0), false, false), &HostImage::Loading, callout), (200.0, 113.0));
    }

    #[test]
    fn decode_width_covers_wide_and_full_width_images() {
        let top = Space { avail: 708.0, frame: 990.0, full: 990.0, overflow: true };
        assert_eq!(top.decode_width(&block(Some(800.0), false, false)), 800.0);
        assert_eq!(top.decode_width(&block(Some(2000.0), false, false)), 990.0);
        assert_eq!(top.decode_width(&block(None, false, true)), 990.0);
        assert_eq!(top.decode_width(&block(None, false, false)), 708.0);
        let callout = Space::contained(620.0);
        assert_eq!(callout.decode_width(&block(Some(1100.0), false, false)), 620.0);
        assert_eq!(callout.decode_width(&block(None, false, true)), 620.0);
    }

    #[test]
    fn aspect_prefers_the_stored_block_aspect_over_the_natural_one() {
        let mut stored = block(Some(590.0), false, false);
        stored.aspect = Some(0.25);
        // The picture decodes at 16:9, but Notion stores a flatter 4:1 block aspect: crop it.
        assert_eq!(aspect_of(&stored, Some([1600.0, 900.0])), 0.25);
        // Without a stored aspect the picture keeps its natural one.
        let mut natural = stored.clone();
        natural.aspect = None;
        assert_eq!(aspect_of(&natural, Some([1600.0, 900.0])), 0.5625);
        // Without either, Notion's 16:9 placeholder.
        assert_eq!(aspect_of(&natural, None), FALLBACK_ASPECT);
    }

    #[test]
    fn block_height_is_used_when_block_aspect_ratio_is_missing() {
        let mut records = notion_model::RecordMap::new();
        let value = serde_json::json!({
            "id": "img", "type": "image", "version": 1, "alive": true, "space_id": "space",
            "parent_id": "page", "parent_table": "block",
            "properties": {"source": [["attachment:f:pic.png"]]},
            "format": {"block_width": 590, "block_height": 295},
        });
        records.insert(notion_model::Pointer::block("img", "space"), notion_model::Record::new(value, None));
        let block = ImageBlock::of(records.block("img").unwrap()).unwrap();
        assert_eq!(block.width, Some(590.0));
        assert_eq!(block.aspect, Some(0.5));
    }

    #[test]
    fn image_block_parses_full_and_page_width_flags_separately() {
        let mut records = notion_model::RecordMap::new();
        let value = serde_json::json!({
            "id": "img", "type": "image", "version": 1, "alive": true, "space_id": "space",
            "parent_id": "page", "parent_table": "block",
            "properties": {"source": [["attachment:f:pic.png"]]},
            "format": {"block_width": 1100, "block_aspect_ratio": 0.5, "block_full_width": true, "block_page_width": false},
        });
        records.insert(
            notion_model::Pointer::block("img", "space"),
            notion_model::Record::new(value, None),
        );
        let block = ImageBlock::of(records.block("img").unwrap()).unwrap();
        assert!(block.full_width);
        assert!(!block.page_width);
        assert_eq!(block.width, Some(1100.0));
    }
}
