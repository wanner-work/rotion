use rune::{Anim, Curve, Easing, TextStyle, tok::Family};

/// Desktop chrome's 150 ms ease for hover fills and revealed actions.
pub const HOVER_FADE: Anim = Anim::new(Curve::tween(0.15, Easing::EASE));
/// The shared shell rhythm, matching OpenCode's floating panels and 28 pt controls.
pub const PANEL_RADIUS: f32 = 12.0;
pub const POPOVER_RADIUS: f32 = 12.0;
pub const CONTROL_H: f32 = 28.0;
pub const SIDEBAR_ROW_H: f32 = 28.0;
pub const SHELL_GUTTER: f32 = 6.0;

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
    pub const H4: TextStyle = Self::editor(17.0, 600.0, 24.0);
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
    /// Whitespace before a title on a page without a cover.
    pub const TITLE_TOP_PADDING: f32 = 80.0;
    pub const BLOCK_PADDING_Y: f32 = 3.0;
    pub const BLOCK_MARGIN_Y: f32 = 1.0;
    /// Combined vertical margins of consecutive blocks.
    pub const BLOCK_GAP: f32 = 2.0;
    pub const LIST_INDENT: f32 = 26.0;
    pub const MARKER_WIDTH: f32 = 24.0;
    pub const TOGGLE_TRIANGLE: f32 = 10.0;
    pub const CHECKBOX: f32 = 16.0;
    /// Handle positions are measured from the leading edge of the block.
    pub const HANDLE_X: f32 = -24.0;
    pub const HANDLE_WIDTH: f32 = 18.0;
    pub const HANDLE_HEIGHT: f32 = 24.0;
    pub const PLUS_X: f32 = -46.0;
    pub const PLUS_SIZE: f32 = 20.0;
    /// Heading margins measured in body ems (2, 1.4 and 1).
    // Heading rhythm: one consistent scale, larger headings get more air.
    // top : bottom ≈ 3 : 1, stepping down by 8 / 2 pt per level.
    pub const H1_MARGIN_TOP: f32 = 40.0;
    pub const H1_MARGIN_BOTTOM: f32 = 12.0;
    pub const H2_MARGIN_TOP: f32 = 32.0;
    pub const H2_MARGIN_BOTTOM: f32 = 10.0;
    pub const H3_MARGIN_TOP: f32 = 24.0;
    pub const H3_MARGIN_BOTTOM: f32 = 8.0;
    pub const H4_MARGIN_TOP: f32 = 16.0;
    pub const H4_MARGIN_BOTTOM: f32 = 6.0;
    pub const DIVIDER_HEIGHT: f32 = 13.0;
    pub const CODE_PADDING_X: f32 = 32.0;
    pub const CODE_PADDING_Y: f32 = 16.0;
    pub const QUOTE_PADDING_LEFT: f32 = 14.0;
    pub const QUOTE_BORDER: f32 = 3.0;
    pub const CALLOUT_PADDING: f32 = 16.0;
}
