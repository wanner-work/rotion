use rune::{Color, Cx, Env, Theme};
use std::sync::LazyLock;

pub const NOTION_COLORS: [&str; 10] = [
    "default", "gray", "brown", "orange", "yellow", "green", "blue", "purple", "pink", "red",
];

#[derive(Clone, Copy, Debug)]
pub struct ColorPair {
    pub text: Color,
    pub background: Color,
}

/// sRGB-authored tokens. The two appearances share the same semantic roles.
#[derive(Debug)]
pub struct Pal {
    pub dark: bool,
    pub bg: Color,
    pub sidebar_bg: Color,
    pub surface: Color,
    pub hover: Color,
    pub active: Color,
    pub border: Color,
    pub table_frame_bg: Color,
    pub table_frame_border: Color,
    pub table_card_bg: Color,
    pub table_card_border: Color,
    pub table_row_divider: Color,
    pub table_card_shadow: Color,
    pub text: Color,
    pub text_muted: Color,
    pub text_faint: Color,
    pub accent: Color,
    /// Notion blue at 14% for selected blocks.
    pub selection: Color,
    pub text_selection: Color,
    pub caret: Color,
    pub danger: Color,
    pub success: Color,
    pub shadow: Color,
    /// Notion's inline code ink (red/salmon) and its translucent grey pill.
    pub inline_code_text: Color,
    pub inline_code_bg: Color,
    /// Ink-filled primary actions and their contrasting label.
    pub button: Color,
    pub button_text: Color,
    /// Slightly firmer than a panel hairline; used for fields and keycaps.
    pub border_strong: Color,
    colors: [ColorPair; 10],
}

impl Pal {
    fn load(dark: bool) -> Self {
        let theme = Theme::from_json(include_str!("../assets/theme.json"), dark)
            .expect("embedded Rotion theme");
        let token = |name: &str| theme.authored(name).expect("missing embedded theme token");
        Self {
            dark,
            bg: token("bg"),
            sidebar_bg: token("sidebar_bg"),
            surface: token("surface"),
            hover: token("hover"),
            active: token("active"),
            border: token("border"),
            table_frame_bg: token("table_frame_bg"),
            table_frame_border: token("table_frame_border"),
            table_card_bg: token("table_card_bg"),
            table_card_border: token("table_card_border"),
            table_row_divider: token("table_row_divider"),
            table_card_shadow: token("table_card_shadow"),
            text: token("text"),
            text_muted: token("text_muted"),
            text_faint: token("text_faint"),
            accent: token("accent"),
            selection: token("selection").alpha(0.14),
            text_selection: token("text_selection"),
            caret: token("caret"),
            danger: token("danger"),
            success: token("success"),
            shadow: token("shadow"),
            inline_code_text: token("inline_code_text"),
            inline_code_bg: token("inline_code_bg"),
            button: token("button"),
            button_text: token("button_text"),
            border_strong: token("border_strong"),
            colors: NOTION_COLORS.map(|name| ColorPair {
                text: token(name),
                background: token(&format!("{name}_background")),
            }),
        }
    }

    pub fn new(dark: bool) -> &'static Self {
        static DARK: LazyLock<Pal> = LazyLock::new(|| Pal::load(true));
        static LIGHT: LazyLock<Pal> = LazyLock::new(|| Pal::load(false));
        if dark { &DARK } else { &LIGHT }
    }

    pub fn from_env(env: Env) -> &'static Self {
        Self::new(env.system_dark)
    }

    pub fn from_cx<S>(cx: &Cx<S>) -> &'static Self {
        Self::new(cx.system_dark())
    }

    /// The ink and chip/callout fill for a database option's color name.
    /// Notion's wire format calls the green swatch "teal"; the picker uses "green".
    pub fn color_pair(&self, name: &str) -> ColorPair {
        let name = if name == "teal" { "green" } else { name };
        self.colors[NOTION_COLORS
            .iter()
            .position(|&token| token == name)
            .unwrap_or(0)]
    }

    /// Resolves a Notion "h" annotation; unknown names get the corresponding default.
    pub fn notion_color(&self, name: &str) -> Color {
        match name.strip_suffix("_background") {
            Some(name) => self.color_pair(name).background,
            None => self.color_pair(name).text,
        }
    }
}
