//! "Move to Applications?" (LetsMove's dialog, drawn in the app's own style): shown over any
//! phase when the app runs from outside the Applications folders (Downloads, a mounted disk
//! image). A small loop shows what the button does: a ghost of the app's icon glides into the
//! Applications folder, which bounces as it lands.

use crate::state::AppState;
use notion_ui::style::HOVER_FADE;
use notion_ui::{Pal, TextStyles as T, icons};
use rune::{Beat, Color, Cursor, Easing, El, Sequence, col, oklch, row, text};

const TILE: f32 = 84.0;
const TRACK: f32 = 300.0;
/// The ghost's travel: from the app tile to the folder tile.
const TRAVEL: f32 = TRACK - TILE;
const PERIOD: f64 = 2.8;

static GHOST: [Beat; 5] = [
    Beat::new(0.0).opacity(0.0),
    Beat::new(0.35).opacity(0.9).scale(1.04).easing(Easing::EASE_OUT),
    Beat::new(1.45).opacity(0.9).scale(0.5).translate(TRAVEL, 0.0).easing(Easing::EASE_IN_OUT),
    Beat::new(1.7).opacity(0.0).scale(0.3).translate(TRAVEL, 4.0).easing(Easing::EASE_IN),
    Beat::new(PERIOD).opacity(0.0).scale(0.3).translate(TRAVEL, 4.0),
];
static FOLDER: [Beat; 5] = [
    Beat::new(0.0),
    Beat::new(1.45),
    Beat::new(1.62).scale(1.09).translate(0.0, -3.0).easing(Easing::EASE_OUT),
    Beat::new(1.95).easing(Easing::EASE_IN_OUT),
    Beat::new(PERIOD),
];
static DOT_0: [Beat; 4] = [Beat::new(0.0).opacity(0.25), Beat::new(0.55).opacity(1.0).scale(1.35), Beat::new(1.0).opacity(0.25), Beat::new(PERIOD).opacity(0.25)];
static DOT_1: [Beat; 4] = [Beat::new(0.0).opacity(0.25), Beat::new(0.85).opacity(1.0).scale(1.35), Beat::new(1.3).opacity(0.25), Beat::new(PERIOD).opacity(0.25)];
static DOT_2: [Beat; 4] = [Beat::new(0.0).opacity(0.25), Beat::new(1.15).opacity(1.0).scale(1.35), Beat::new(1.6).opacity(0.25), Beat::new(PERIOD).opacity(0.25)];

pub fn overlay(s: &AppState, pal: &'static Pal) -> Option<El> {
    let prompt = s.updater.move_prompt.as_ref()?;
    let scrim = col()
        .key("move-scrim")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(Color::BLACK.alpha(if pal.dark { 0.5 } else { 0.22 }));

    let primary_label = if prompt.busy { "Moving…" } else { "Move to Applications" };
    let primary = button(pal, "move-confirm", primary_label, true, prompt.busy)
        .on_press_tx(|s: &mut AppState, tx| crate::updater::move_to_applications(s, tx));
    let secondary = button(pal, "move-dismiss", "Not Now", false, prompt.busy)
        .on_press_tx(|s: &mut AppState, tx| crate::updater::dismiss_move(s, tx));

    let mut body = col()
        .w_full()
        .px(28.0)
        .pt(22.0)
        .pb(24.0)
        .gap(10.0)
        .child(text("Move to Applications?").font(T::CHROME_TITLE).color(pal.text))
        .child(
            text("Notion (Rune) is running from outside your Applications folder. Move it there to open it from Launchpad and Spotlight, and so it can keep itself up to date.")
                .font(T::CHROME)
                .color(pal.text_muted)
                .wrap(),
        );
    if let Some(error) = &prompt.error {
        body = body.child(
            row()
                .w_full()
                .px(10.0)
                .py(8.0)
                .radius(8.0)
                .fill(pal.danger.alpha(0.1))
                .child(text(error.clone()).font(T::CHROME_SMALL).color(pal.danger).wrap()),
        );
    }
    body = body.child(
        row()
            .w_full()
            .pt(12.0)
            .gap(8.0)
            .center_y()
            .child(checkbox(pal, prompt.dont_ask))
            .child(row().grow(1.0))
            .child(secondary)
            .child(primary),
    );

    let card = notion_ui::widgets::floating(
        pal,
        col().key("move-dialog").w(480.0).radius(16.0).clip_rounded(16.0).role("dialog").label("Move to Applications?"),
    )
    .child(illustration(s, pal))
    .child(body)
    .modal_trap();

    Some(
        col()
            .key("move-overlay")
            .w_full()
            .h_full()
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .center()
            .child(scrim)
            .child(card),
    )
}

/// The header: app tile → travelling dots → Applications folder, on a soft dawn gradient.
fn illustration(s: &AppState, pal: &'static Pal) -> El {
    let (top, bottom) = if pal.dark {
        (oklch(0.32, 0.06, 265.0), oklch(0.24, 0.04, 300.0))
    } else {
        (oklch(0.95, 0.035, 250.0), oklch(0.93, 0.045, 310.0))
    };
    let app_tile = |key: &str| -> El {
        match s.updater.app_icon.as_ref().filter(|i| i.is_ready() && i.error().is_none()) {
            Some(image) => row().key(key.to_owned()).size(TILE, TILE).pixels_fit(image.pixels(), rune::SurfaceFit::Fit),
            None => row()
                .key(key.to_owned())
                .size(TILE, TILE)
                .center()
                .radius(20.0)
                .fill(Color::WHITE)
                .border(1.0, Color::BLACK.alpha(0.08))
                .child(text("N").font(T::H1).color(Color::BLACK)),
        }
    };
    let dot = |key: &str, beats: &'static [Beat]| {
        row().key(key.to_owned()).size(7.0, 7.0).radius(4.0).fill(pal.text_muted).sequence(Sequence::new(beats).repeating())
    };
    let folder = col()
        .key("move-folder")
        .size(TILE, TILE)
        .center()
        .radius(20.0)
        .linear_gradient(std::f32::consts::PI, [(0.0, oklch(0.80, 0.11, 235.0)), (1.0, oklch(0.62, 0.17, 255.0))])
        .box_shadow(rune::Shadow { y: 6.0, blur: 14.0, color: oklch(0.55, 0.15, 255.0).alpha(0.35), ..rune::Shadow::default() })
        .sequence(Sequence::new(&FOLDER).repeating())
        .child(icons::ic(&icons::FOLDER, 40.0, Color::WHITE));
    let caption = |label: &str| text(label.to_owned()).font(T::CHROME_SMALL).color(pal.text_muted);
    let track = row()
        .key("move-track")
        .w(TRACK)
        .h(TILE)
        .center_y()
        .child(app_tile("move-app"))
        .child(
            row()
                .grow(1.0)
                .center()
                .gap(10.0)
                .child(dot("move-dot-0", &DOT_0))
                .child(dot("move-dot-1", &DOT_1))
                .child(dot("move-dot-2", &DOT_2)),
        )
        .child(folder)
        // The ghost rides above the track, from the app tile into the folder.
        .child(
            app_tile("move-ghost")
                .absolute(0.0, 0.0)
                .a11y_hidden()
                .sequence(Sequence::new(&GHOST).repeating()),
        );
    let captions = row()
        .w(TRACK + 40.0)
        .child(col().w(TILE + 40.0).center().child(caption("Notion (Rune)")))
        .child(row().grow(1.0))
        .child(col().w(TILE + 40.0).center().child(caption("Applications")));
    col()
        .key("move-illustration")
        .w_full()
        .pt(30.0)
        .pb(18.0)
        .gap(10.0)
        .center()
        .gradient(top, bottom)
        .child(track)
        .child(captions)
}

fn checkbox(pal: &'static Pal, checked: bool) -> El {
    row()
        .key("move-dont-ask")
        .gap(8.0)
        .center_y()
        .role("checkbox")
        .label("Don't ask again")
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 2.0, pal.accent.alpha(0.42))
        .cursor(Cursor::Pointer)
        .on_press_tx(|s: &mut AppState, tx| {
            if let Some(p) = &mut s.updater.move_prompt {
                p.dont_ask = !p.dont_ask;
            }
            tx.instant();
        })
        .child(
            row()
                .size(16.0, 16.0)
                .center()
                .radius(4.0)
                .fill(if checked { pal.button } else { Color::TRANSPARENT })
                .border(1.0, if checked { pal.button } else { pal.border_strong })
                .child(icons::ic(&icons::CHECK, 12.0, if checked { pal.button_text } else { Color::TRANSPARENT })),
        )
        .child(text("Don't ask again").font(T::CHROME).color(pal.text_muted))
}

fn button(pal: &'static Pal, key: &str, label: &str, primary: bool, disabled: bool) -> El {
    let (fill, color) = if primary { (pal.button, pal.button_text) } else { (pal.hover, pal.text) };
    let hover = if primary { fill.mix(if pal.dark { Color::BLACK } else { Color::WHITE }, 0.1) } else { pal.active };
    row()
        .key(key.to_owned())
        .h(34.0)
        .px(16.0)
        .center()
        .radius(9.0)
        .fill(fill)
        .hover_fill(hover)
        .hover_motion(HOVER_FADE, HOVER_FADE)
        .opacity(if disabled { 0.6 } else { 1.0 })
        .role("button")
        .label(label.to_owned())
        .focusable(!disabled)
        .press_on_return()
        .focus_ring(1.0, 2.0, pal.accent.alpha(0.42))
        .cursor(if disabled { Cursor::Default } else { Cursor::Pointer })
        .child(text(label.to_owned()).font(T::CHROME_MEDIUM).color(color))
}