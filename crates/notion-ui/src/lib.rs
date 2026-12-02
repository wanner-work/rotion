//! Theme, typography, page geometry and controls for Notion Rune.
pub mod icons;
mod palette;
pub mod style;
pub mod widgets;

pub use palette::{ColorPair, NOTION_COLORS, Pal};
pub use style::{EditorMetrics, TextStyles};

#[doc = include_str!("../../../docs/rune-text-layout.md")]
pub mod text_layout {}

#[cfg(test)]
mod tests;

pub mod property_icons;
