//! Renderer-owned loading animations exist only while the relevant job is pending.
use rune::{Color, El, Icon, LoopSpec, el, icon};

static ARC: Icon = Icon {
    name: "loading-arc",
    view: 16.0,
    body: r#"<path d="M8 2 A6 6 0 1 1 2 8" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/>"#,
};

pub fn spinner(size: f32, color: Color) -> El {
    spinner_turning(size, color, true)
}

/// The spinner's arc, turning only when `turning` (a hidden spinner costs no frames).
pub fn spinner_turning(size: f32, color: Color, turning: bool) -> El {
    let arc = icon(&ARC, size)
        .size(size, size)
        .color(color)
        .icon_stroke_scale(notion_ui::icons::stroke_scale(size, ARC.view, 1.8)).role("progressbar").label("Loading");
    if turning { arc.looping(LoopSpec::rotation(0.9)) } else { arc }
}

pub fn skeleton(width: f32, height: f32, color: Color, key: impl Into<String>) -> El {
    el().key(key.into())
        .size(width, height)
        .radius(4.0)
        .fill(color)
        .looping(LoopSpec::opacity(1.45, 0.0, 0.48, 1.0))
}
