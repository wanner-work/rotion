use rune::{Anim, Color, Curve, Easing, El, Shadow, TextStyle, tok::Family};

/// Desktop chrome's 150 ms ease for hover fills and revealed actions.
pub const HOVER_FADE: Anim = Anim::new(Curve::tween(0.15, Easing::EASE));
/// The shared shell rhythm, matching OpenCode's floating panels and 28 pt controls.
pub const PANEL_RADIUS: f32 = 10.0;
pub const POPOVER_RADIUS: f32 = 12.0;
pub const CONTROL_H: f32 = 28.0;
pub const SIDEBAR_ROW_H: f32 = 26.0;
pub const SHELL_GUTTER: f32 = 6.0;

/// OpenCode's main frame edge (`--v2-elevation-raised`): no border, a 0.5 pt ring outside the
/// box over two soft drops, and in dark a copy of the box 0.5 pt up that lights its top edge.
/// Layers in the order OpenCode's `elevate` pushes them (the ring and the lit edge first).
pub fn raised(el: El, dark: bool) -> El {
    let drop = |y: f32, blur: f32, spread: f32, color: Color| Shadow { y, blur, spread, color, ..Shadow::default() };
    let white = |a: f32| Color::WHITE.alpha(a);
    let black = |a: f32| Color::BLACK.alpha(a);
    let layers = if dark {
        [
            drop(2.0, 4.0, 0.0, black(0.30)),
            drop(1.0, 2.0, 0.0, black(0.30)),
            drop(0.0, 0.0, 0.5, white(0.16)),
            drop(-0.5, 0.0, 0.0, white(0.06)),
        ]
    } else {
        [
            drop(2.0, 4.0, 0.0, black(0.04)),
            drop(1.0, 2.0, -1.0, black(0.08)),
            drop(0.0, 0.0, 0.5, black(0.12)),
            Shadow::default(),
        ]
    };
    layers.into_iter().rev().fold(el, El::box_shadow)
}
/// Register in `AppSpec::fonts` for the same variable Inter weights as the chrome reference.
pub const CHROME_FONTS: &[&[u8]] = &[include_bytes!(
    "../../../vendor/rune/themes/opencode/assets/fonts/InterVariable.ttf"
)];

pub struct TextStyles;
impl TextStyles {
    pub const CHROME_SMALL: TextStyle = Self::chrome(12.0, 440.0, 16.0);
    pub const CHROME: TextStyle = Self::chrome(13.0, 440.0, 16.0);
    pub const CHROME_MEDIUM: TextStyle = Self::chrome(13.0, 530.0, 16.0);
    pub const CHROME_LARGE: TextStyle = Self::chrome(14.0, 530.0, 20.0);
    pub const CHROME_TITLE: TextStyle = Self::chrome(22.0, 600.0, 28.0);
    pub const BODY: TextStyle = Self::editor(16.0, 400.0, 24.0);
    pub const TITLE: TextStyle = Self::editor(40.0, 700.0, 48.0);
    pub const H1: TextStyle = Self::editor(30.0, 600.0, 39.0);
    pub const H2: TextStyle = Self::editor(24.0, 600.0, 31.2);
    pub const H3: TextStyle = Self::editor(20.0, 600.0, 26.0);
    /// Notion's Heading 4 (block type `header_4`).
    pub const H4: TextStyle = Self::editor(18.0, 600.0, 23.4);
    pub const QUOTE: TextStyle = Self::BODY;
    pub const CALLOUT: TextStyle = Self::BODY;
    pub const CODE: TextStyle = TextStyle::new(14.0, 400.0)
        .family(Family::SystemMono)
        .lh(21.0);

    const fn chrome(size: f32, weight: f32, line: f32) -> TextStyle {
        TextStyle::new(size, weight)
            .family(Family::Named("Inter"))
            .lh(line)
            .tracking(-0.04)
    }

    const fn editor(size: f32, weight: f32, line: f32) -> TextStyle {
        TextStyle::new(size, weight)
            .family(Family::Named("System Font"))
            .lh(line)
    }
}

/// Dimensions in logical points (CSS pixels at 1×); multiply once at the text layout boundary.
pub struct EditorMetrics;
impl EditorMetrics {
    /// Text column on a standard Notion page, excluding the outside gutters.
    pub const CONTENT_MAX_WIDTH: f32 = 708.0;
    pub const SIDE_PADDING: f32 = 96.0;
    /// Whitespace before a title on a page without a cover (Notion: about 115 pt
    /// from the top bar to the icon, which is 108 pt above the 78 pt icon plus glyph inset).
    pub const TITLE_TOP_PADDING: f32 = 132.0;
    /// Padding above and below every text line (Notion: 2 px).
    pub const BLOCK_PADDING_Y: f32 = 2.0;
    pub const BLOCK_MARGIN_Y: f32 = 1.0;
    /// Combined vertical margins of consecutive blocks.
    pub const BLOCK_GAP: f32 = 2.0;
    pub const LIST_INDENT: f32 = 26.0;
    /// Marker column of list items; their text starts 26 pt in (Notion).
    pub const MARKER_WIDTH: f32 = 26.0;
    pub const TOGGLE_TRIANGLE: f32 = 10.0;
    pub const CHECKBOX: f32 = 16.0;
    /// Handle positions are measured from the leading edge of the block.
    pub const HANDLE_X: f32 = -24.0;
    pub const HANDLE_WIDTH: f32 = 18.0;
    pub const HANDLE_HEIGHT: f32 = 24.0;
    pub const PLUS_X: f32 = -46.0;
    pub const PLUS_SIZE: f32 = 20.0;
    // Heading spacing lives in notion-editor's `render::blocks::spacing` (measured in Notion).
    pub const DIVIDER_HEIGHT: f32 = 13.0;
    pub const CODE_PADDING_X: f32 = 32.0;
    pub const CODE_PADDING_Y: f32 = 16.0;
    /// Notion: 3 px bar, then 14 px to the text.
    pub const QUOTE_PADDING_LEFT: f32 = 14.0;
    pub const QUOTE_BORDER: f32 = 3.0;
    pub const CALLOUT_MARGIN: f32 = 8.0;
    pub const CALLOUT_BORDER: f32 = 1.0;
    pub const CALLOUT_PADDING: f32 = 12.0;
    pub const CALLOUT_RADIUS: f32 = 10.0;
    pub const CALLOUT_ICON: f32 = 24.0;
    pub const CALLOUT_ICON_FONT: f32 = 21.6;
    pub const CALLOUT_ICON_TOP: f32 = 7.5;
    pub const CALLOUT_GUTTER: f32 = 8.0;
}
