//! The disk image window's background (scripts/bundle-app): 660 × 400 points, the app's icon at
//! (170, 190) and the Applications folder at (490, 190) placed by Finder on top, a travelling-dots
//! arrow between them and a hint below. Rendered with Rune:
//!
//! ```sh
//! cargo run -p notion-rune --example dmg-background -- --snap app/dmg/background.png --size 660x400 --scale 1
//! cargo run -p notion-rune --example dmg-background -- --snap app/dmg/background@2x.png --size 660x400 --scale 2
//! tiffutil -cathidpicheck app/dmg/background.png app/dmg/background@2x.png -out app/dmg/background.tiff
//! ```

use notion_ui::{TextStyles as T, icons};
use rune::{AppSpec, Color, Cx, El, col, oklch, row, text};

fn view(_: &(), _: &mut Cx<()>) -> El {
    let dot = |alpha: f32| row().size(7.0, 7.0).radius(4.0).fill(oklch(0.55, 0.05, 265.0).alpha(alpha));
    let arrow = row()
        .absolute(250.0, 190.0 - 12.0)
        .w(160.0)
        .h(24.0)
        .center()
        .gap(10.0)
        .child(dot(0.25))
        .child(dot(0.45))
        .child(dot(0.7))
        .child(icons::ic(&icons::ARROW_RIGHT, 22.0, oklch(0.5, 0.06, 265.0)));
    let hint = col()
        .absolute(0.0, 318.0)
        .w(660.0)
        .center()
        .gap(4.0)
        .child(text("Drag Notion (Rune) into Applications").font(T::CHROME_LARGE).color(oklch(0.35, 0.03, 265.0)))
        .child(text("Then open it from Launchpad or Spotlight. It keeps itself up to date.").font(T::CHROME_SMALL).color(oklch(0.5, 0.03, 265.0)));
    // Soft glows behind where Finder puts the two icons.
    let glow = |x: f32, hue: f32| {
        row()
            .absolute(x - 60.0, 190.0 - 60.0)
            .size(120.0, 120.0)
            .radius(60.0)
            .fill(oklch(0.9, 0.07, hue).alpha(0.35))
            .box_shadow(rune::Shadow { blur: 70.0, spread: 10.0, color: oklch(0.9, 0.08, hue).alpha(0.55), ..rune::Shadow::default() })
    };
    col()
        .w(660.0)
        .h(400.0)
        .gradient(oklch(0.985, 0.012, 250.0), oklch(0.955, 0.03, 300.0))
        .child(glow(170.0, 40.0))
        .child(glow(490.0, 240.0))
        .child(arrow)
        .child(hint)
}

fn main() {
    rune::App::new(AppSpec {
        fonts: notion_ui::style::CHROME_FONTS,
        families: ("Inter", "ui-monospace"),
        ..AppSpec::new("DMG background", (660.0, 400.0), || (), view)
    })
    .run();
}