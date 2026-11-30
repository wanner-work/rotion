# Rune API notes for Notion Rune

Verified against the local **vendor/rune** checkout on **notion-rune** and the read-only **opencode-rune-ref** checkout. Paths below are relative to those roots unless absolute. **The local fork contains both planned patches**: (P1) **rune::text::measure::with_text_system**, **wrap_width_px** and **TextSystem::layout_epoch** are public; (P2) retained text layouts and hit-test origins are available through **Runtime::text_flow** / **Tx::text_flow**. See [docs/rune-text-layout.md](rune-text-layout.md) for the worked geometry/API contract and a compiling-style example. Do not prefer upstream Rune docs over these notes.
Rune's frame model is single-threaded: views, handlers, layout, poll and animation sampling run on the UI thread. **AppHandle** and **Waker** are the safe ways to wake it from workers. No app disk or network I/O belongs in **init**, **view**, handlers or **poll**.
## 1. Application structure, state and background work

### AppSpec and entry points

Source: **crates/rune/src/tooling.rs**.
~~~rust
pub struct AppSpec<S: 'static> {
    pub title: &'static str,
    pub size: (f32, f32),
    pub min_size: Option<(f32, f32)>,
    pub init: fn() -> S,
    pub view: fn(&S, &mut Cx<S>) -> El,
    pub scenes: &'static [(&'static str, fn(&mut S))],
    pub fonts: &'static [&'static [u8]],
    pub families: (&'static str, &'static str),
    pub setup: Option<fn(&mut S, Waker)>,
    pub poll: Option<fn(&mut S, f64, &mut Tx) -> bool>,
    pub on_key: Option<fn(&mut S, &KeyEvent, &mut Tx) -> bool>,
}
impl<S: 'static> AppSpec<S> {
    pub fn new(
        title: &'static str,
        size: (f32, f32),
        init: fn() -> S,
        view: fn(&S, &mut Cx<S>) -> El,
    ) -> Self;
}
~~~
Defaults from **AppSpec::new**: **min_size: None** (ultimately 420×400 unless overridden), **scenes: &[]**, **fonts: &[]**, **families: ("Inter", "ui-monospace")**, and no setup/poll/on_key. **size** and **min_size** are logical points. **scenes** are named state mutations used by **--scene**, not separate view functions.
A minimal shape (based on **examples/fetch/src/lib.rs**):
~~~rust
fn main() {
    let spec = AppSpec {
        scenes: &[("loaded", |s: &mut State| s.loaded = true)],
        setup: Some(setup), poll: Some(poll), on_key: Some(on_key),
        ..AppSpec::new("Notion Rune", (1280.0, 800.0), State::new, view)
    };
    App::new(spec)
        .titlebar(Titlebar::new(44.0).traffic_lights(16.0, 15.0))
        .standard_menus().run();
}
fn view(s: &State, cx: &mut Cx<State>) -> El {
    col().w_full().h_full().fill(pal(cx.system_dark()).bg)
}
~~~
**rune::run(spec)** is the simpler entry point when no **App** builder options or handles are needed. **App::init** accepts a capturing initializer:
~~~rust
pub fn init(mut self, f: impl FnOnce() -> S + 'static) -> Self; // app/run.rs
~~~
There is **no on_ready field in AppSpec**. It is an **App**/**WindowSpec** builder hook:
~~~rust
pub fn on_ready(mut self, f: impl FnMut(&crate::WindowHandle) + 'static) -> Self;
// crates/rune/src/app/hooks.rs
~~~
It runs after the first frame is ready, once per native creation. Ordinary headless runs do not call it; **--realtime** does. Start slow startup work here rather than before the first frame. The callback receives only a **WindowHandle**; clone an **AppHandle** beforehand to update state, exactly as **examples/fetch/src/lib.rs** does:
~~~rust
let app = App::new(spec);
let handle = app.handle();
app.on_ready(move |_| {
    handle.update(|s, tx| {
        tx.instant();
        start_loading(s);
    });
})
.run();
~~~
### Cx, Tx and state changes

A view borrows **&S** and gets **&mut Cx\<S\>**. Handlers run later with **&mut S** and usually **&mut Tx**:
~~~rust
el().on_press(|s: &mut State| s.count += 1)
el().on_press_tx(|s: &mut State, tx: &mut Tx| {
    s.count += 1;
    tx.instant();
})
~~~
A normal handler marks state changed and causes a commit. **Tx::instant()** snaps this change's layout and presence instead of animating it; use it for initial data landing and direct manipulation. **Tx::live_only()** is only for handlers that changed **Live** values or nothing visible; never use it after changing ordinary state read by the view. **Tx::request_poll()** asks for another poll (including after a **live_only** handler).
Useful **Cx** methods (**crates/rune/src/runtime/cx.rs**, **runtime/layout_read.rs**):
~~~rust
pub fn env(&self) -> Env;
pub fn system_dark(&self) -> bool;
pub fn titlebar_inset(&self) -> f32;
pub fn chrome_insets(&self) -> crate::ChromeInsets;
pub fn system_reduced_motion(&self) -> bool;
pub fn layout(&self, key: &str) -> Option<[f32; 4]>;
pub fn layout_with<T: PartialEq + 'static>(
    &self, key: &str, f: impl Fn([f32; 4]) -> T + 'static
) -> Option<T>;
pub fn layout_size(&self, key: &str) -> Option<[f32; 2]>;
pub fn window_layout(&self, key: &str) -> Option<[f32; 4]>;
pub fn window_layout_with<T: PartialEq + 'static>(
    &self, key: &str, f: impl Fn([f32; 4]) -> T + 'static
) -> Option<T>;
~~~
**layout** ignores scroll offset (good for dimensions); **window_layout** includes current scrolling (good for a floating overlay). Rects are **[x, y, w, h]** in logical points. Prefer **layout_size** or a cheap **layout_with** projection so a scroll does not rebuild the view. Environment changes, including dark mode and scale, invalidate memos automatically.
### Waker, channels and poll

**Waker** is **std::sync::Arc\<dyn Fn() + Send + Sync\>** (**crates/rune-core/src/lib.rs**). Attach it in **setup**:
~~~rust
fn setup(s: &mut State, waker: Waker) {
    s.search.set_waker(waker.clone());
    s.worker_wake = Some(waker);
}
fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    while let Ok(msg) = s.rx.try_recv() {
        apply_message(s, msg);
        changed = true;
    }
    if changed && s.initial_load { tx.instant(); }
    changed
}
~~~
**now** is seconds since app start (virtual in headless runs), not a delta. Return **true** only when visible state changed. **poll** runs before queued input and again after non-live handlers; avoid unbounded loops and do not perform I/O in it.
For a custom worker, send results over **crossbeam_channel** and call the waker after each send/batch. Alternatively use **AppHandle** from any thread (**crates/rune/src/app/handle.rs**):
~~~rust
pub fn wake(&self);
pub fn update(&self, f: impl FnOnce(&mut S, &mut Tx) + Send + 'static);
pub fn update_if(&self, f: impl FnOnce(&mut S, &mut Tx) -> bool + Send + 'static);
~~~
**update** runs its closure on the UI thread in call order and wakes the app. **update_if(false)** avoids a redraw; side effects in **Tx** still happen. For example:
~~~rust
let handle = app.handle();
rune::task::spawn("load-page", move || {
    let result = blocking_load(); // worker thread
    handle.update(move |s, tx| {
        s.page = result;
        tx.instant();
    });
})?;
~~~
**rune::task::spawn** and **serve** (**crates/rune-core/src/task.rs**):
~~~rust
pub fn spawn(
    name: impl Into<String>,
    work: impl FnOnce() + Send + 'static
) -> std::io::Result<()>;
pub fn serve<T: Send + 'static>(
    name: impl Into<String>,
    rx: std::sync::mpsc::Receiver<T>,
    each: impl FnMut(T) -> std::ops::ControlFlow<()> + Send + 'static,
) -> std::io::Result<()>;
~~~
### Latest: debounced latest-wins work

Source: **crates/rune-core/src/latest.rs**.
~~~rust
pub struct Latest<T: Send + 'static> { /* private */ }
impl<T: Send + 'static> Latest<T> {
    pub fn new(waker: Waker) -> Self;
    pub fn debounce(mut self, wait: Duration) -> Self;
    pub fn set_waker(&self, waker: Waker);
    pub fn request<K: Send + 'static>(
        &self, input: K, work: impl FnOnce(K) -> T + Send + 'static
    );
    pub fn request_opt<K: Send + 'static>(
        &self, input: K, work: impl FnOnce(K) -> Option<T> + Send + 'static
    );
    pub fn take(&self) -> Option<T>; pub fn is_pending(&self) -> bool;
    pub fn cancel(&self);
}
~~~
The closure runs on a small shared worker pool. Older answers are dropped, including an old answer that finishes after a newer one. Build it in **init**, attach the waker in **setup**, and take the answer in **poll**:
~~~rust
struct State { query: TextEdit, hits: Vec<Hit>, remote: Latest<Vec<Hit>> }
fn init() -> State {
    State { remote: Latest::default().debounce(Duration::from_millis(200)), ..State::default() }
}
// In the field's on_input_change:
s.remote.request(s.query.text.clone(), |q| search_notion(&q));
// setup / poll:
s.remote.set_waker(waker);
let Some(hits) = s.remote.take() else { return false };
s.hits = hits;
true
~~~
Dropping **Latest** cancels future landing. Cancel in **on_close** if a retained app state should stop requests when its window closes.
## 2. Elements, layout and interaction

### Constructors and stacking

Source: **crates/rune/src/el.rs**.
~~~rust
pub fn el() -> El;
pub fn row() -> El;
pub fn col() -> El;
pub fn text(content: impl Into<String>) -> El;
pub fn rich(content: impl Into<String>, spans: Vec<Span>) -> El;
pub fn spacer() -> El;
impl El {
    pub fn key(mut self, key: impl Into<String>) -> Self;
    pub fn child(mut self, child: El) -> Self;
    pub fn children(mut self, children: impl IntoIterator<Item = El>) -> Self;
}
~~~
There is no separate **stack()** constructor. **el()** is the generic flex container (row direction by default); stack children by putting absolute/pinned children in any parent. Every element is **position: relative** by default, so it is the containing block for absolute children. Paint order follows child order; **.raise()** lifts an element without restructuring. **el()** and **text()** default to row direction, **col()** to column.
Common layout builders (**el/layout.rs**, **el/layout/spacing.rs**, **el/layout/place.rs**):
~~~rust
pub fn w(mut self, w: f32) -> Self; pub fn h(mut self, h: f32) -> Self;
pub fn size(mut self, w: f32, h: f32) -> Self;
pub fn w_full(mut self) -> Self; pub fn h_full(mut self) -> Self;
pub fn w_frac(mut self, f: f32) -> Self; pub fn h_frac(mut self, f: f32) -> Self;
pub fn w_fit(mut self) -> Self; pub fn h_fit(mut self) -> Self;
pub fn grow(mut self, g: f32) -> Self; pub fn shrink(mut self) -> Self;
pub fn min_w(mut self, w: f32) -> Self; pub fn min_h(mut self, h: f32) -> Self;
pub fn max_w(mut self, w: f32) -> Self; pub fn max_h(mut self, h: f32) -> Self;
pub fn padding(mut self, p: f32) -> Self; pub fn gap(mut self, g: f32) -> Self;
pub fn px(mut self, p: f32) -> Self; pub fn py(mut self, p: f32) -> Self;
pub fn pt(mut self, p: f32) -> Self; pub fn pr(mut self, p: f32) -> Self;
pub fn pb(mut self, p: f32) -> Self; pub fn pl(mut self, p: f32) -> Self;
pub fn center(mut self) -> Self; pub fn center_y(mut self) -> Self;
pub fn items_center(mut self) -> Self; pub fn justify_between(mut self) -> Self;
pub fn justify_end(mut self) -> Self; pub fn flex_wrap(mut self) -> Self;
pub fn absolute(mut self, left: f32, top: f32) -> Self;
pub fn pin(
    self, left: Option<f32>, top: Option<f32>,
    right: Option<f32>, bottom: Option<f32>
) -> Self;
~~~
**grow(g)** is **flex: g 1 0**, not “fill remaining intrinsic height.” Bound an ancestor and put **.min_h(0.0)** on every nested vertical flex column between it and a scrolling/growing child. **shrink()** handles horizontal min-width only; it does not replace **.min_h(0.0)**.
A typical shell row:
~~~rust
row()
    .w_full().h(28.0).px(8.0).gap(8.0).center_y()
    .radius(6.0)
    .fill(if active { p.pressed } else { Color::TRANSPARENT })
    .hover(p.hover)
    .on_press_tx(move |s: &mut State, tx| open_page(s, &id, tx))
    .child(text(title).grow(1.0).shrink().truncate())
~~~
### Text styles, rich spans and colours

**TextStyle** and **Family**: **crates/rune-core/src/tok.rs**.
~~~rust
pub enum Family { Sans, Mono, Named(&'static str), SystemMono }
pub struct TextStyle {
    pub size: f32,
    pub weight: f32,
    pub family: Family,
    pub line_height: f32,       // 0 = 1.25 * size
    pub tracking: f32,
    pub variations: &'static str,
    pub features: &'static str,
    pub optical_size: OpticalSize,
    pub italic: bool,
}
impl TextStyle {
    pub const fn new(size: f32, weight: f32) -> TextStyle;
    pub const fn italic(mut self) -> TextStyle; pub const fn mono(mut self) -> TextStyle;
    pub const fn family(self, family: Family) -> TextStyle;
    pub const fn lh(self, line_height: f32) -> TextStyle;
    pub const fn tracking(self, tracking: f32) -> TextStyle;
    pub const fn variations(self, variations: &'static str) -> TextStyle;
    pub const fn features(self, features: &'static str) -> TextStyle;
    pub const fn optical_size(self, size: f32) -> TextStyle;
    pub fn line_px(&self) -> f32;
}
~~~
For Notion's editor on macOS use:
~~~rust
let sf_pro = TextStyle::new(16.0, 400.0)
    .lh(24.0)
    .family(Family::Named("System Font"));
let sf_mono = TextStyle::new(14.0, 400.0)
    .lh(20.0)
    .family(Family::SystemMono); // resolves .SF NS Mono, then Menlo
let inter = TextStyle::new(13.0, 440.0).lh(16.0);
~~~
**Family::Named("System Font")** is explicitly handled by the CoreText loader and resolves SF's hidden **.SF NS** family. **Family::Named** can also hold a CSS list such as **"Iosevka, JetBrains Mono"**. **AppSpec::families** sets the default Sans/Mono slots; **AppSpec::fonts** contains static font bytes and replaces built-in Inter when nonempty. Prefer **include_bytes!** rather than reading fonts in a view.
**Span**: **crates/rune-text/src/layout/span.rs**.
~~~rust
pub struct Span {
    pub start: u32,
    pub end: u32,
    pub weight: Option<f32>,
    pub mono: bool,
    pub size: Option<f32>,
    pub color: Option<Color>,
    pub bg: Option<Color>,
    pub bg_pad: f32,
    pub underline: Option<Color>,
    pub italic: bool,
}
impl Span {
    pub fn new(start: usize, end: usize) -> Span;
    pub fn weight(mut self, weight: f32) -> Span; pub fn bold(mut self) -> Span; // 600
    pub fn italic(mut self) -> Span; pub fn mono(mut self) -> Span;
    pub fn size(mut self, size: f32) -> Span; pub fn color(mut self, color: Color) -> Span;
    pub fn bg(mut self, color: Color, pad: f32) -> Span;
    pub fn underline(mut self, color: Color) -> Span;
}
~~~
Ranges are UTF-8 **byte offsets**, not characters. Example:
~~~rust
let body = "Bold and code";
let bold_end = 4;
let code_start = 9;
rich(body, vec![
    Span::new(0, bold_end).bold(),
    Span::new(code_start, body.len()).mono().bg(p.inline_code_bg, 2.0),
])
.font(sf_pro)
.color(p.text)
.wrap();
~~~
Useful text builders include **.font(style)**, **.color(c)**, **.wrap()**, **.wrap_anywhere()**, **.truncate()**, **.single_line()** and **.spans(more_spans)** (the latter decorates without replacing the source model).
**Color** (**crates/rune-core/src/color.rs**) is linear sRGB with straight alpha:
~~~rust
pub struct Color { pub r: f32, pub g: f32, pub b: f32, pub a: f32 }
pub fn oklch(l: f32, c: f32, h: f32) -> Color;
pub fn oklcha(l: f32, c: f32, h: f32, a: f32) -> Color;
pub fn hex(s: &str) -> Option<Color>; // #rgb, #rrggbb, #rrggbbaa
impl Color {
    pub const TRANSPARENT: Color;
    pub const WHITE: Color;
    pub const BLACK: Color;
    pub fn alpha(self, a: f32) -> Color;
    pub fn mix(self, other: Color, t: f32) -> Color;
}
~~~
Visual builders (**el/visuals/paint.rs**, **interaction.rs**):
~~~rust
pub fn fill(mut self, c: Color) -> Self; pub fn radius(mut self, r: f32) -> Self;
pub fn corners(mut self, r: [f32; 4]) -> Self; // tl,tr,br,bl
pub fn border(mut self, width: f32, c: Color) -> Self;
pub fn border_sides(mut self, widths: [f32; 4], c: Color) -> Self;
pub fn border_layout(mut self) -> Self; pub fn box_shadow(mut self, s: Shadow) -> Self;
pub fn shadow(mut self, y: f32, blur: f32, color: Color) -> Self;
pub fn opacity(mut self, o: f32) -> Self; pub fn clip_soft(mut self, fade: f32) -> Self;
pub fn hover(mut self, c: Color) -> Self; pub fn press(mut self, c: Color) -> Self;
pub fn hover_fill(mut self, c: Color) -> Self; pub fn press_fill(mut self, c: Color) -> Self;
~~~
Borders paint inside and take zero layout space unless **border_layout()** is added. **shadow**'s blur is CSS-style **2σ**. Hover/press retarget paint tracks without rebuilding the view. For hover-revealed handles, use **.hover_group()** on the row and **.group_opacity(rest, hovered)** on the handle, or **.on_hover_change** when state is really needed.
### Focus, keys, pointer and paste

~~~rust
pub fn focusable(mut self, enabled: bool) -> Self;                 // el/focus.rs
pub fn on_key<S: 'static>(
    mut self, f: impl Fn(&mut S, &KeyEvent, &mut Tx) -> bool + 'static
) -> Self;
pub fn on_key_preview<S: 'static>(
    mut self, f: impl Fn(&mut S, &KeyEvent, &mut Tx) -> bool + 'static
) -> Self;
pub fn on_press<S: 'static>(mut self, f: impl Fn(&mut S) + 'static) -> Self;
pub fn on_press_tx<S: 'static>(
    mut self, f: impl Fn(&mut S, &mut Tx) + 'static
) -> Self;
pub fn cursor(mut self, cursor: Cursor) -> Self;                  // layout/pointer.rs
pub fn on_hover_change<S: 'static>(
    mut self, f: impl Fn(&mut S, bool, &mut Tx) + 'static
) -> Self;
~~~
**KeyEvent** and **Mods**: **crates/rune-edit/src/keys.rs**.
~~~rust
pub struct KeyEvent { pub key: Key, pub mods: Mods }
pub struct Mods {
    pub shift: bool,
    pub cmd: bool, // primary: Command on macOS, Ctrl elsewhere
    pub alt: bool,
    pub ctrl: bool,
    pub logo: bool,
}
pub enum Key {
    Text(String), Enter, Backspace, Delete,
    Left, Right, Up, Down, Home, End, PageUp, PageDown,
    Insert, PrintScreen, ScrollLock, Pause, Escape, Tab,
    Command(char), Function(u8), ContextMenu,
    Modifier { modifier: Modifier, pressed: bool },
    Media(MediaKey), BrowserBack, BrowserForward,
    // non_exhaustive: include a wildcard arm
}
impl KeyEvent {
    pub fn is_command(&self, c: char) -> bool;
}
~~~
**Command(c)** is lowercased. Check **ev.mods.shift**, **.alt** and **.ctrl** for the rest of the chord. **Key::Text** carries typed text; structural shortcuts must be intercepted before calling **TextEdit::key_in**. A root custom editor should be **.focusable(true).cursor(Cursor::Text).on_key(...)**; the app-level **AppSpec::on_key** receives unhandled keys. **tx.key_repeat()** distinguishes auto-repeat. Key routing is documented in **crates/rune/README.md** under “Key routing”; preview handlers run outermost-first, normal **El::on_key** innermost-first and are skipped while a text field has focus.
For robust cross-platform shortcuts use **Chord** (**crates/rune/src/input/chord.rs**):
~~~rust
let open = Chord::parse("mod+p").unwrap();
let back = Chord::parse("mod+bracketleft").unwrap();
if open.matches_tx(ev, tx) { /* ... */ }
if ev.is_command('w') && !ev.mods.shift { /* ... */ }
~~~
Drag and paste (**el/handlers.rs**):
~~~rust
pub fn on_drag<S: 'static>(
    mut self, f: impl Fn(&mut S, &mut Drag, &mut Tx) + 'static
) -> Self;
pub fn drag_threshold(mut self, points: f32) -> Self;
pub fn on_paste_content<S: 'static>(
    mut self, f: impl Fn(&mut S, &ClipboardContent, &mut Tx) + 'static
) -> Self;
pub struct Drag {
    pub phase: Phase,       // Down, Move, Up
    pub x: f32, pub y: f32, // element-local points
    pub w: f32, pub h: f32,
    pub start_x: f32, pub start_y: f32,
    pub dx: f32, pub dy: f32,
    pub data: f32,
    pub clicks: u32,
    // private cancellation/window/screen fields; use methods below
}
impl Drag {
    pub fn cancelled(&self) -> bool;
    pub fn window_point(&self) -> [f32; 2];
    pub fn screen_point(&self) -> Option<(i32, i32)>;
}
~~~
Use **.drag_threshold(0.0)** for immediate editor selection drag. **clicks** is 1, 2, 3… for repeated presses within the system interval and 4 pt. Always handle **Phase::Up** and **drag.cancelled()**.
Text highlights (**el/text/spans.rs**, **rune-text/layout/span.rs**):
~~~rust
pub fn text_highlights(
    mut self, highlights: impl IntoIterator<Item = TextHighlight>
) -> Self;
pub struct TextHighlight {
    pub start: u32, pub end: u32,
    pub bg: Color,
    pub fg: Option<Color>,
    pub ring: Option<(Color, f32)>,
    pub pad: f32,
    pub radius: f32,
    pub vpad: f32,
    pub key: Option<String>,
}
impl TextHighlight {
    pub fn new(range: std::ops::Range<usize>, bg: Color) -> TextHighlight;
    pub fn color(mut self, c: Color) -> Self;
    pub fn ring(mut self, c: Color, width: f32) -> Self;
    pub fn pad(mut self, pad: f32) -> Self;
    pub fn radius(mut self, radius: f32) -> Self;
    pub fn vpad(mut self, vpad: f32) -> Self;
    pub fn key(mut self, key: impl Into<String>) -> Self;
}
~~~
Highlights are paint-only and do not reshape text. They can be named for **Tx::scroll_center**/scroll positioning.
### Scroll views and virtual rows

~~~rust
pub fn scroll(mut self, spec: ScrollSpec) -> Self;
pub fn scroll_x(mut self) -> Self;
pub fn scroll_xy(mut self) -> Self;
pub struct ScrollSpec { pub stick_bottom: bool }
impl Tx {
    pub fn scroll_into_view(&mut self, key: impl Into<String>);
    pub fn scroll_into_view_in(&mut self, scope: impl Into<String>, key: impl Into<String>);
    pub fn scroll_center(&mut self, key: impl Into<String>);
    pub fn scroll_to_y(&mut self, key: impl Into<String>, y: f32);
    pub fn scroll_to(&mut self, key: impl Into<String>, x: f32, y: f32);
    pub fn scroll_to_instant(&mut self, key: impl Into<String>, x: f32, y: f32);
}
~~~
**scroll_to_y** is instant, clamped and stops momentum. **scroll_to** glides; **scroll_to_instant** does not. Give the viewport a key and bounded height.
**virtual_rows** exact signature (**el/virtual_rows.rs**):
~~~rust
pub fn virtual_rows<S: 'static>(
    mut self,
    count: usize,
    estimated_row_height: f32,
    key: impl for<'a> Fn(&'a S, usize) -> std::borrow::Cow<'a, str> + 'static,
    build: impl Fn(&S, usize) -> El + 'static,
) -> Self;
~~~
The same element must have **.growth(GrowthSpec::default())**, be inside a vertical **.scroll(..)** viewport and hold no other children. Example copied in shape from the source docs:
~~~rust
col().key("editor-scroll")
    .grow(1.0).min_h(0.0)
    .scroll(ScrollSpec { stick_bottom: false })
    .child(
        col().key("blocks")
            .growth(GrowthSpec::default())
            .virtual_rows(
                s.blocks.len(),
                28.0,
                |s: &State, i| s.blocks[i].id.as_str().into(),
                |s: &State, i| {
                    let b = &s.blocks[i];
                    memo(&b.id, b.version, || block_view(b))
                },
            )
            .virtual_rows_version(s.blocks_version),
    )
~~~
The key callback runs per row; build runs only for mounted rows. Never capture a row index in a handler—capture its stable ID. Offscreen rows have no elements, focus targets, layout or accessibility nodes. **virtual_rows_append_only()** and **.virtual_overscan(overscan, edge)** are optional. **Tx::scroll_into_view** can mount an unrealized row by key.
### Anchored overlays and point overlays

Source: **crates/rune/src/el/anchor.rs**.
~~~rust
pub enum Side { Top, Bottom, Left, Right }
pub fn above(mut self, key: impl Into<String>, gutter: f32) -> Self;
pub fn anchored(
    mut self, key: impl Into<String>, side: Side, align: Align, gap: f32
) -> Self;
pub fn anchored_fit(
    mut self, key: impl Into<String>, side: Side, align: Align, gap: f32
) -> Self;
pub fn anchored_unscaled(mut self) -> Self;
pub fn anchored_round(mut self) -> Self;
pub fn anchored_in(mut self, boundary_key: impl Into<String>) -> Self;
~~~
Mount popovers at the root to escape clipping ancestors. **anchored** flips/clamps to the window; **anchored_fit** also limits main/cross-axis size so a scrolling menu stays visible. Add **.modal(true, |s| close(s))** or **.modal_tx** when focus trap/Escape/outside press semantics are wanted.
There is no **anchored_to_point(x, y)** builder. For a caret/point popover, mount a tiny keyed anchor at the computed point and anchor the real surface to it:
~~~rust
let anchor = el().key("caret-popover-anchor")
    .absolute(caret_x, caret_y).size(1.0, caret_h);
let popup = col().key("slash-menu")
    .w(280.0).max_h(360.0)
    .anchored_fit("caret-popover-anchor", Side::Bottom, Align::Start, 4.0)
    .fill(p.raised).radius(8.0);
root.child(anchor).child(popup)
~~~
### memo, Tracked and region

~~~rust
pub fn memo(
    id: impl Into<String>, version: impl std::hash::Hash,
    build: impl FnOnce() -> El
) -> El; // crates/rune/src/memo.rs
pub fn region(id: impl Into<String>, build: impl FnOnce() -> El) -> El;
pub fn region_with(
    id: impl Into<String>, inputs: impl std::hash::Hash,
    build: impl FnOnce() -> El
) -> El; // crates/rune/src/memo/region.rs
pub struct Tracked<T> { /* private */ }
impl<T> Tracked<T> {
    pub fn new(value: T) -> Self;
    pub fn untracked(this: &Self) -> &T;
    pub fn touch(this: &Self);
    pub fn id(this: &Self) -> u32;
    pub fn version(this: &Self) -> u64;
}
~~~
**Tracked\<T\>** derefs to **T**; reading inside a region subscribes, and any **&mut** borrow bumps the version even if nothing actually changed. Use **Tracked::untracked(&field)** in handlers/poll when only reading. **region** is a memo whose version is its tracked and **Cx** reads; **region_with** adds untracked inputs such as a palette or width.
Use **memo(block.id, (block.version, style, width.to_bits()), || ...)** per block/row. Include everything captured by handlers or read from untracked state in the version, but not the global clock or whole-document version. Memo IDs must be unique within one view build.
## 3. Text input, headless TextEdit and IME

### Search box with Rune's text_input

Source: **crates/rune/src/el/input.rs**.
~~~rust
pub fn text_input(edit: &TextEdit, style: TextStyle) -> El;
~~~
The element clones the display model; route changes back using **on_edit**. Important handlers:
~~~rust
pub fn on_edit<S: 'static>(
    self, f: impl for<'a> Fn(&'a mut S) -> &'a mut TextEdit + 'static
) -> Self; // el/text/selection.rs
pub fn on_input_change<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self;
pub fn on_input_key<S: 'static>(
    mut self, f: impl Fn(&mut S, &KeyEvent, &mut Tx) -> bool + 'static
) -> Self;
pub fn on_input_paste<S: 'static>(
    mut self, f: impl Fn(&mut S, &ClipboardContent, &mut Tx) -> bool + 'static
) -> Self;
pub fn on_submit<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self;
~~~
A palette search field:
~~~rust
let field = text_input(&s.query, TextStyle::new(14.0, 400.0))
    .key("quick-find")
    .label("Search")
    .single_line()
    .grow(1.0).shrink().min_w(0.0)
    .color(p.text)
    .placeholder("Search pages", p.muted)
    .caret(p.text, p.selection)
    .on_edit(|s: &mut State| &mut s.query)
    .on_input_change(|s: &mut State, _| {
        s.remote.request(s.query.text.clone(), |q| search(&q));
    })
    .on_input_key(|s: &mut State, ev, tx| palette_key(s, ev, tx));
~~~
Optional **rune-kit** (**crates/rune-kit/src/controls/text_input/mod.rs**) wraps the same element with themed chrome:
~~~rust
TextInput::new(&s.query).label("Search").placeholder("Search pages").width(None)
    .on_edit(|s: &mut State| &mut s.query)
    .on_change(|s: &mut State, _| query_changed(s)).build(&kit)
~~~
The kit is not necessary for the editor; plain Rune gives full control.
### TextEdit headless

**TextEdit** is a model, independent of GPU/window runtime (**crates/rune-edit/src/lib.rs**):
~~~rust
pub struct TextEdit {
    pub text: String,
    pub anchor: usize,
    pub focus: usize,
    pub focused: bool,
    pub affinity: parley::Affinity,
    // rich model/history/composition are private
}
pub struct EditOutcome {
    pub submit: bool,
    pub copy: Option<String>,
    pub blur: bool,
}
impl TextEdit {
    pub fn new(text: impl Into<String>) -> TextEdit;
    pub fn from_parts(
        text: impl Into<String>, marks: Vec<MarkRange>, blocks: Vec<Block>
    ) -> TextEdit;
    pub fn rich(mut self) -> Self;
    pub fn set_caret(&mut self, byte: usize);
    pub fn set_selection(&mut self, anchor: usize, focus: usize);
    pub fn range(&self) -> (usize, usize); pub fn selected(&self) -> &str;
    pub fn insert(&mut self, s: &str);
    pub fn replace_text(&mut self, text: impl Into<String>);
    pub fn preedit(&self) -> Option<(&str, Option<(usize, usize)>)>;
    pub fn preedit_clauses(&self) -> Vec<Clause>; pub fn is_composing(&self) -> bool;
    pub fn cancel_composition(&mut self); pub fn finish_composition(&mut self) -> bool;
    pub fn display(&self) -> (String, Option<(usize, usize)>);
    pub fn clear_history(&mut self); pub fn break_history_group(&mut self);
}
~~~
Input methods (**rune-edit/src/input.rs**):
~~~rust
pub fn key(&mut self, ev: &KeyEvent, layout: Option<&Layout<Ink>>) -> EditOutcome;
pub fn key_in(
    &mut self, ev: &KeyEvent, layout: Option<TextFlow<'_>>
) -> EditOutcome;
pub fn key_in_read_only(
    &mut self, ev: &KeyEvent, layout: Option<TextFlow<'_>>
) -> EditOutcome;
pub fn ime(&mut self, ev: &Ime) -> EditOutcome;
pub fn paste(&mut self, s: &str) -> EditOutcome;
pub fn paste_html(&mut self, html_str: &str, plain: &str) -> EditOutcome;
pub fn paste_html_with_pills(&mut self, html_str: &str, plain: &str) -> EditOutcome;
~~~
**new** puts anchor/focus at the end. Plain fields do not enable formatting shortcuts or rich paste; call **.rich()** if wanted. **key_in** handles grapheme/word movement, selection, standard edit chords and vertical movement against the supplied layout. With **None**, vertical/visual-line behavior necessarily degrades to model-line behavior. For Notion, intercept document structure, clipboard and undo/redo **before** calling it. Its key handler records its own history; there is no permanent “history off” flag, so do not call its **undo**/**redo**, and clear/break its history at model replacement boundaries as appropriate.
Useful standalone movement functions (**rune-edit/src/lib.rs**, **caret_motion.rs**):
~~~rust
pub fn prev_word_in(s: &str, i: usize, pills: &[(usize, usize)]) -> usize;
pub fn next_word_in(s: &str, i: usize, pills: &[(usize, usize)]) -> usize;
pub fn visual_in(text: TextFlow<'_>, at: usize, side: parley::Affinity, arrow: CaretArrow, hidden: bool)
    -> Option<(CaretLanding, rune_text::Flow)>;
pub fn classify_caret_key(
    ev: &KeyEvent, macos: bool, line_home_end: bool
) -> Option<(CaretMove, bool)>;
~~~
### Custom editor IME

Builder hook:
~~~rust
pub fn on_ime(
    self, f: fn(&mut S, &crate::Ime, &mut Tx) -> bool
) -> Self; // crates/rune/src/app/hooks.rs
~~~
Element marker (**crates/rune/src/el/layout/pointer.rs**):
~~~rust
pub fn ime_cursor(mut self) -> Self;
~~~
Put **.ime_cursor()** on the drawn caret only while the custom editor has the keyboard. Its drawn rect positions the IME candidate window. A focused **text_input** wins over it. Events go to **App::on_ime** when no field owns IME:
~~~rust
let app = App::new(spec).on_ime(|s: &mut State, ev: &Ime, tx: &mut Tx| {
    let Some(edit) = s.active_text_edit() else { return false };
    let outcome = edit.ime(ev);
    if outcome.submit { s.submit_active(); }
    tx.instant();
    true
});
~~~
**Ime** (**rune-edit/src/ime.rs**):
~~~rust
pub enum Ime {
    Preedit(String, Option<(usize, usize)>, Vec<Clause>),
    Commit(String),
    Select(std::ops::Range<usize>),
    Enabled,
    Disabled,
}
~~~
Preedit cursor and clause ranges are byte offsets in the preedit. **Clause::new(range)** and **.target()** identify the converted clause. **TextEdit::display()** returns display text with preedit and selection information; **preedit()**/**preedit_clauses()** provide underlines. Return **false** when no editor handles the event. While a composition is active, Return/Escape are consumed by IME routing rather than also reaching the editor.
One limitation relevant to reconversion: runtime surrounding-text publication (**RuntimeCore::ime_text**) currently comes only from a focused built-in **text_input**, not a custom **App::on_ime** editor. Basic preedit/commit works with **.ime_cursor**; do not assume custom surrounding-text feed exists.
## 4. Text measuring, layout and geometry

### Simple measurement functions

Everything in **rune_text** is re-exported as **rune::text** (**crates/rune/src/text.rs**). Source: **crates/rune-text/src/measure.rs**.
~~~rust
pub fn measure(
    text: &str, spans: &[Span], style: TextStyle, max_width: Option<f32>
) -> (f32, f32);
pub fn measure_with(
    text: &str, spans: &[Span], style: TextStyle,
    max_width: Option<f32>, options: RichLayoutOptions
) -> (f32, f32);
pub fn measure_lines(
    text: &str, style: TextStyle, max_width: Option<f32>
) -> Vec<(std::ops::Range<usize>, f32)>; // byte range, baseline
pub fn measure_inline(
    text: &str, spans: &[Span], boxes: &[(usize, InlineBox)],
    style: TextStyle, max_width: Option<f32>
) -> (f32, f32);
pub fn measure_inline_with(
    text: &str, spans: &[Span], boxes: &[(usize, InlineBox)],
    style: TextStyle, max_width: Option<f32>, options: RichLayoutOptions
) -> (f32, f32); // same plus RichLayoutOptions
pub fn content_widths(
    text: &str, spans: &[Span], style: TextStyle
) -> (f32, f32); // min-content, max-content, unrounded
pub fn advance(text: &str, style: TextStyle) -> f32;
pub fn primary_extents(style: TextStyle) -> Option<(f32, f32)>;
pub fn ascii_metrics(style: TextStyle) -> Option<([f32; 95], f32, bool)>;
pub fn font_epoch() -> u64; pub fn wrap_width_px(content_width: f32, scale: f32) -> f32;
pub fn ink(text: &str, style: TextStyle) -> Option<TextInk>;
~~~
**max_width** for these convenience functions is in points. **measure** rounds widths to 1/64 point and uses exact line heights. **Some(0.0)** gives min-content. **measure_lines** excludes trailing CR/LF from each returned range. **TextInk** contains **bounds: [x,y,w,h]** and coverage-weighted **mass**, with **.centre()** and **.optical(pull)**.
**RichLayoutOptions** (**rune-text/src/layout/rich.rs**) provides **new()**, **align(parley::Alignment)**, **wrap_anywhere()** and **direction(rune::Direction)** builders.
### Runtime's TextSystem and exact rich layout

The local P1 API (**rune-text/src/measure.rs**):
~~~rust
pub fn with_text_system<R>(f: impl FnOnce(&mut TextSystem) -> R) -> R;
pub fn wrap_width_px(content_width: f32, scale: f32) -> f32; // width * scale + 1/256
impl TextSystem { pub fn layout_epoch(&self) -> u64; }
~~~
Inside a window's **setup** or **view**, this borrows that window's actual text system and cache. Outside that scope it uses the thread fallback system. Recursive measurement while borrowing the fallback can panic; do not nest calls. It does not make text shaping safe to share across threads. Cache block layouts on the UI thread with the key **(text, spans, style, wrap_width_px(width_pt, scale), scale, font_epoch, layout_epoch)**. **layout_epoch** is window-local and changes when a worker-loaded installed/fallback face actually arrives, even if family names do not change. The returned **TextLayout** is reference-counted and owns a cheap reference to Rune's cached shaped layout; it is not a cross-thread message.
See **docs/rune-text-layout.md** for a full doc-test covering identical allocation, hit-test/caret conversion and neighbour-line navigation.
**TextSystem** constructors/layout (**rune-text/src/system/fonts.rs**, **layout/rich.rs**, **paragraphs/layout.rs**):
~~~rust
pub fn new(fonts: &[&'static [u8]], families: (&str, &str)) -> Self;
pub fn for_window(fonts: &[&'static [u8]], families: (&str, &str)) -> Self;
pub fn layout_rich(
    &mut self, text: &str, spans: &[Span], style: TextStyle,
    scale: f32, max_width: Option<f32>
) -> Rc<parley::Layout<Ink>>;
pub fn layout_aligned(
    &mut self, text: &str, spans: &[Span], style: TextStyle,
    scale: f32, max_width: Option<f32>, align: parley::Alignment
) -> Rc<parley::Layout<Ink>>;
pub fn layout_rich_with(
    &mut self, text: &str, spans: &[Span], style: TextStyle,
    scale: f32, max_width: Option<f32>, options: RichLayoutOptions
) -> Rc<parley::Layout<Ink>>;
pub fn layout_text(
    &mut self, spec: &TextInput<'_>, input: bool, scale: f32,
    max_width: Option<f32>, align: parley::Alignment,
    prev: Option<&TextLayout>
) -> TextLayout;
~~~
**Here scale and max_width are device pixels**, unlike the simple **measure\*** functions. The runtime lays out an explicitly sized text at **wrap_width_px(content_width_pt, scale)** (currently **content_width_pt * scale + 1/256**), so use exactly that for the final painted block—not a bare multiplication. Keep text, spans, style, direction and wrap policy identical to **rich()**, or geometry will diverge. **with_text_system** lives at **rune::text::measure::with_text_system**, not at the **rune::text** root; **wrap_width_px** is alongside it.
~~~rust
use rune::text::measure::{with_text_system, wrap_width_px};
let laid = with_text_system(|ts| ts.layout_rich_with(
    &block.text, &block.spans, block.style, scale,
    Some(wrap_width_px(block_width_pt, scale)), RichLayoutOptions::new(),
));
let flow = rune::text::TextFlow::Single(laid);
let caret = flow.caret(byte, parley::layout::Affinity::Downstream, 1.5);
let hit = flow.hit(local_x_px, local_y_px);
~~~
**TextLayout** / **TextFlow** (**rune-text/src/paragraphs/types.rs**, **flow.rs**):
~~~rust
pub enum TextLayout {
    Single(Rc<Layout<Ink>>),
    Paragraphs(Rc<ParagraphLayout>),
}
impl TextLayout {
    pub fn single(&self) -> Option<&Rc<Layout<Ink>>>;
    pub fn view(&self) -> TextFlow<'_>;
}
impl<'a> TextFlow<'a> {
    pub fn width(self) -> f32; pub fn full_width(self) -> f32;
    pub fn height(self) -> f32;
    pub fn caret(self, at: usize, side: parley::layout::Affinity, size: f32) -> parley::BoundingBox;
    pub fn hit(self, x: f32, y: f32) -> Hit;
    pub fn line_edge(self, at: usize, end: bool) -> usize;
    pub fn edge_line_hit(self, x: f32, first: bool) -> (usize, parley::layout::Affinity);
    pub fn move_line(self, at: usize, down: bool, goal: Option<f32>) -> Option<(usize, f32)>;
    pub fn move_line_strict(
        self, at: usize, side: parley::layout::Affinity,
        down: bool, goal: Option<f32>
    ) -> Option<(usize, parley::layout::Affinity, f32)>;
    pub fn range_boxes(self, a: usize, b: usize, pill_boxes: bool) -> Vec<(parley::BoundingBox, f32)>;
    pub fn inline_range_boxes(self, a: usize, b: usize) -> Vec<parley::BoundingBox>;
    pub fn line_bounds(self, at: usize, side: parley::layout::Affinity) -> (f32, f32);
}
~~~
**Hit** has public **index**, **side**, and **before**. Layout coordinates and returned boxes are device px. **range_boxes** selects across wrapped lines; **inline_range_boxes** gives font-metric boxes for link/highlight geometry.
### Free functions on a single Parley layout

**rune-text/src/layout/cursor.rs** exports these public functions (several are **#[doc(hidden)]** but callable):
~~~rust
pub fn cursor_geometry(
    cursor: &parley::editing::Cursor,
    layout: &parley::Layout<Ink>, size: f32
) -> parley::BoundingBox;
pub fn cursor_from_point(
    layout: &parley::Layout<Ink>, x: f32, y: f32
) -> parley::editing::Cursor;
pub fn line_edge(layout: &parley::Layout<Ink>, byte: usize, end: bool) -> usize;
pub fn line_edge_with_affinity(
    layout: &parley::Layout<Ink>, byte: usize,
    side: parley::layout::Affinity, end: bool
) -> (usize, parley::layout::Affinity);
pub fn move_line(
    layout: &parley::Layout<Ink>, byte: usize, down: bool, goal: Option<f32>
) -> Option<(usize, f32)>;
pub fn move_line_strict(
    layout: &parley::Layout<Ink>, byte: usize,
    side: parley::layout::Affinity, down: bool, goal: Option<f32>
) -> Option<(usize, parley::layout::Affinity, f32)>;
pub fn range_boxes(layout: &parley::Layout<Ink>, a: usize, b: usize, pill_boxes: bool)
    -> Vec<(parley::BoundingBox, usize)>; // box, line index
pub fn visual_step(
    layout: &parley::Layout<Ink>, at: usize,
    side: parley::layout::Affinity, right: bool, word: bool
) -> Option<(usize, parley::layout::Affinity)>;
pub fn space_ahead(
    layout: &parley::Layout<Ink>, at: usize,
    side: parley::layout::Affinity, right: bool
) -> bool;
~~~
**move_line_strict** returns **None** at both document visual ends, which is what cross-block Up/Down needs. Non-strict **move_line** returns byte 0 moving up from the first line and **None** moving down from the last.
Height helpers (**rune-text/src/layout/line_metrics.rs**):
~~~rust
pub fn layout_height(l: &Layout<Ink>, style: TextStyle, scale: f32) -> f32;
pub fn spec_height(
    l: &Layout<Ink>, style: TextStyle, scale: f32, exact: bool
) -> f32;
pub fn text_width(px: f32) -> f32;
~~~
Parley itself is re-exported as **rune::text::parley**; **Layout::lines()**, **Line::text_range()** and **Line::metrics()** provide line breaks, baseline, advance and block bounds.
### Retained layout from what was actually painted (P2)

**PresentedTextFlow**: **crates/rune/src/runtime/elements/reads.rs**.
~~~rust
pub struct PresentedTextFlow {
    pub layout: TextLayout,
    pub origin: [f32; 2],
    pub scale: f32,
}
~~~
**window_point = origin + layout_position / scale**; origin is logical window points and scale is layout device px per logical point. Access it synchronously in tests or deferred from a handler:
~~~rust
pub fn text_flow(&self, key: &str) -> Option<crate::PresentedTextFlow>;
// Runtime<S>, runtime/api/elements.rs
pub fn text_flow<S: 'static>(
    &mut self,
    key: impl Into<String>,
    f: impl FnOnce(&mut S, Option<crate::PresentedTextFlow>, &mut Tx) + 'static,
);
// Tx, el/tx/pick.rs; callback runs after this handler, before its commit
~~~
This excludes text fields, positioned/shared/rotated/secure text and unmounted/exiting text. It is intended for keyed **rich()** elements—the same rendering strategy as Notion's editor. Use it to verify the app-computed layout against the painted one, not as a general cross-thread layout cache. The worked example and full coordinate contract are in **docs/rune-text-layout.md**.
Built-in text-field helpers also exist:
~~~rust
pub fn text_offset_at(&self, key: &str, x: f32, y: f32) -> Option<usize>; // Runtime
pub fn text_line(&self, key: &str, byte: usize) -> Option<TextLine>;      // Runtime
pub fn caret(&self, key: &str) -> Option<[f32; 4]>;                     // Cx
pub fn selection_rects(&self) -> Vec<[f32; 4]>;                         // Cx
pub fn field_selection_rects(&self, key: &str) -> Vec<[f32; 4]>;        // Cx
~~~
### Still private / do not call

- **rune_text::measure::with_text** is the private alias; call public **rune::text::measure::with_text_system** (not **rune::text::with_text_system**).
- **TextSystem::content_widths** and **layout_inline_with** are **pub(crate)**. Use the public free **content_widths** / **measure_inline\*** or **layout_rich_with**.
- **TextInput::plain** is **pub(crate)**; construct **TextInput** literally if using **layout_text**, or use **layout_rich\***.
- **RuntimeCore::text_flow** and its text-system field are internal. Use **Runtime::text_flow**, **Tx::text_flow**, or **with_text_system**.
## 5. Animation and timers

Renderer-owned loops (**rune-motion/src/looping.rs**, **rune/src/el/motion.rs**):
~~~rust
pub struct LoopSpec {
    pub period: f64,
    pub delay: f64,
    pub kind: LoopKind,
}
impl LoopSpec {
    pub const fn opacity(period: f64, delay: f64, low: f32, high: f32) -> Self;
    pub const fn rotation(period: f64) -> Self;
    pub const fn slide(period: f64, from: [f32; 2], to: [f32; 2]) -> Self;
    pub fn cycle(cycle: Cycle) -> Self;
    pub fn sequence(frames: Sequence) -> Self;
    pub const fn easing(mut self, easing: Easing) -> Self;
}
impl El {
    pub fn looping(mut self, spec: rune_motion::LoopSpec) -> Self;
    pub fn loop_times(mut self, times: u32) -> Self; // slide loops only
    pub fn motion(mut self, s: Spring) -> Self;
    pub fn offset_motion(mut self, anim: impl Into<Anim>) -> Self;
    pub fn opacity_motion(mut self, anim: impl Into<Anim>) -> Self;
    pub fn transition(mut self, t: Transition) -> Self;
}
~~~
Caret blink without rebuilding state:
~~~rust
el().key("caret")
    .absolute(x, y).size(1.5, line_h)
    .fill(p.text)
    .looping(LoopSpec::opacity(1.06, 0.0, 0.0, 1.0))
    .ime_cursor()
~~~
Remove/remount or change the key to restart the loop. **Spring::new(duration, bounce)** has perceptual seconds and **bounce** in **(-1, 1)**; **Spring::NONE** snaps. **Tx::motion(spring)** overrides layout motion for one change; **Tx::instant()** suppresses it.
Timers (**crates/rune/src/el/tx.rs**):
~~~rust
pub fn wake_after(&mut self, duration: std::time::Duration);
pub fn wake_at(&mut self, due: f64);
pub fn clock(&self) -> f64;
~~~
They schedule a frame/poll, not a view commit. **wake_after(Duration::ZERO)** in every poll drives a custom animation at display cadence until stopped. For a one-shot state machine store **due = tx.clock() + delay**, call **tx.wake_at(due)**, and in poll check **now >= due**. For autoscroll, schedule only while dragging near an edge and call **tx.scroll_to_y** as needed.
## 6. Clipboard, files, URLs, menus, windows and macOS chrome

### Clipboard

**ClipboardContent** (**crates/rune/src/clipboard/content.rs**):
~~~rust
pub fn new(text: impl Into<String>) -> Self;
pub fn with_html(mut self, html: impl Into<String>) -> Self;
pub fn with_rtf(mut self, rtf: impl Into<String>) -> Self;
pub fn with_image(mut self, image: ClipboardImage) -> Self;
pub fn with_files(mut self, files: impl IntoIterator<Item = PathBuf>) -> Self;
pub fn text(&self) -> &str; pub fn html(&self) -> Option<&str>;
pub fn rtf(&self) -> Option<&str>; pub fn image(&self) -> Option<&ClipboardImage>;
pub fn files(&self) -> &[PathBuf];
~~~
**ClipboardImage::from_png(bytes) -> Option\<Self\>** and **from_rgba(width, height, rgba) -> Option\<Self\>** expose **png()** and **size()**.
**Tx** clipboard calls (**clipboard/tx.rs**) are requests executed by the shell's clipboard worker:
~~~rust
pub fn copy(&mut self, text: impl Into<String>);
pub fn copy_rich(&mut self, content: ClipboardContent);
pub fn copy_image(&mut self, image: &crate::Image);
pub fn request_paste(&mut self);
pub fn read_clipboard<S: 'static>(
    &mut self,
    f: impl FnOnce(&mut S, &ClipboardContent, &mut Tx) + 'static
);
~~~
**\*_then** variants report success/failure on a later frame. There is no synchronous UI-thread OS clipboard read. **request_paste** pastes to the focused field or root paste handler; **read_clipboard** only reads. HTML read from other apps is sanitized but remains untrusted input. For multi-block copy:
~~~rust
tx.copy_rich(ClipboardContent::new(markdown).with_html(html));
~~~
On macOS all forms are written; Windows/Linux choose one rich representation as documented in source.
### File drag/drop and opening paths/URLs

~~~rust
pub fn on_drop_files<S: 'static>(
    mut self,
    f: impl Fn(&mut S, &[std::path::PathBuf], &mut Tx) + 'static
) -> Self;
pub fn accepts_extensions(mut self, extensions: &[&str]) -> Self;
pub fn accepts_drag<S: 'static>(
    self, accepts: impl Fn(&S, &[std::path::PathBuf]) -> bool + 'static
) -> Self;
pub fn on_drop_hover<S: 'static>(mut self, f: impl Fn(&mut S, bool, &mut Tx) + 'static) -> Self;
pub fn on_drop_move<S: 'static>(mut self, f: impl Fn(&mut S, PointerEvent, &mut Tx) + 'static) -> Self;
~~~
See **examples/drop-files/src/main.rs**. Paths arrive after the drop; hand them to a worker for reading/upload. **on_drop_hover_within**/**on_drop_move_within** observe descendants without owning the drop. **DragItem** supports dragging files/text/images **out** through **.drag_out(|s| Option\<DragItem\>)** (**drag_out/mod.rs**).
~~~rust
pub fn open_url(&mut self, url: &str) -> Result<(), OpenUrlError>; // Tx
pub fn open_path(&mut self, path: impl AsRef<Path>) -> Result<(), OpenPathError>;
pub fn reveal_path(&mut self, path: impl AsRef<Path>) -> Result<(), OpenPathError>;
~~~
Use these from handlers; they open the system browser/file manager. **open_url_then** gives a later result callback.
### Native menus and shortcuts

Native menus are builders on **App**, not **AppSpec** (**native_menu/mod.rs**):
~~~rust
pub fn menu_item(self, item: MenuItem<S>) -> Self; // App
pub fn set_menu(
    &self, items: impl IntoIterator<Item = MenuItem<S>>
) -> Result<(), MenuError>; // AppHandle
impl<S> MenuItem<S> {
    pub fn new(title: impl Into<String>, action: fn(&mut S, &mut Tx)) -> Self;
    pub fn with_action(title: impl Into<String>,
        action: impl Fn(&mut S, &mut Tx) + Send + Sync + 'static) -> Self;
    pub fn submenu(title: impl Into<String>, items: impl IntoIterator<Item = MenuItem<S>>) -> Self;
    pub fn separator() -> Self; pub fn id(mut self, id: impl Into<String>) -> Self;
    pub fn menu(mut self, title: impl Into<String>) -> Self;
    pub fn after(mut self, anchor: impl Into<String>) -> Self;
    pub fn key_equivalent(mut self, shortcut: Shortcut) -> Self; pub fn keys_first(mut self) -> Self;
    pub fn enabled(mut self, enabled: bool) -> Self; pub fn checked(mut self, checked: bool) -> Self;
}
~~~
Example:
~~~rust
let shortcut = |s: &str| s.parse::<rune::Shortcut>().unwrap();
let app = App::new(spec)
    .standard_menus()
    .menu_item(MenuItem::new("New Tab", new_tab)
        .id("new-tab").menu("File")
        .key_equivalent(shortcut("cmd+t")).keys_first())
    .menu_item(MenuItem::new("Quick Find", quick_find)
        .id("quick-find").menu("File")
        .key_equivalent(shortcut("cmd+p")).keys_first())
    .menu_item(MenuItem::new("Back", back)
        .id("back").menu("Navigate")
        .key_equivalent(shortcut("cmd+bracketleft")).keys_first());
~~~
Use **cmd+w** for Close Tab and **cmd+n** for New Page. **Shortcut** accepts physical US names such as **bracketleft**/**bracketright**. **keys_first()** is important: otherwise AppKit delivers a menu equivalent before focused controls/modals. With it, Rune key routing gets first chance and the menu action runs only if nothing consumed the chord. **.standard_menus()** supplies native Edit and Window items, including Close ⌘W, whose unhandled fallback closes the window.
For app-owned **AppSpec::on_key**, use the same action functions as the menu items so behavior cannot diverge.
### Multiple windows

**App::window** adds another independent retained tree before **run** (**app.rs**):
~~~rust
pub fn window<T: 'static>(
    &mut self, spec: WindowSpec<T>
) -> (AppHandle<T>, WindowHandle);
~~~
~~~rust
let mut app = App::new(main_spec);
let (login_handle, login_window) = app.window(
    WindowSpec::new("login", login_spec)
);
app.run();
~~~
Closing a secondary window hides it and retains state; quitting either quits the process. Focus/input/clocks remain window-local. **WindowHandle::open/show/focus/close** controls it. Another pattern is **rune::open_window(WindowSpec)** during the running app (**window/spec/erased.rs**), or **rune::run_windows(|displays| vec![WindowSpec...])** for initial factories. Headless selection uses **--window KEY**.
A WKWebView login window should be a separate native window/host owned on the main thread, with only messages crossing into Rune state; do not construct AppKit objects in a worker.
### Dark mode and native titlebar

**ColorScheme::{System, Light, Dark}** defaults to System. Use **App::color_scheme**, **WindowSpec::color_scheme**, **Tx::set_color_scheme**, or **AppHandle::set_color_scheme** only for an explicit override. The view should select palette via **cx.system_dark()**.
**Chrome** (**tooling.rs**):
~~~rust
pub struct Chrome {
    pub full_size_content: bool,
    pub traffic_lights: Option<(f32, f32)>,
    pub drag_regions: bool,
}
~~~
**Titlebar** (**window/titlebar.rs**) is the recommended higher-level API:
~~~rust
pub const fn new(height: f32) -> Self;
pub const fn traffic_lights(mut self, x: f32, y: f32) -> Self;
pub const fn controls(mut self, shown: bool) -> Self;
~~~
On macOS **App::titlebar(...)** creates full-size content under a transparent titlebar, enables **.window_drag()** regions only and places native traffic lights. Coordinates are the close button's top-left in points from the window's top-left. Use **cx.chrome_insets()** (**leading**, **trailing**, **height**, **top**) or **cx.titlebar_inset()** to keep controls clear. Mark titlebar backgrounds **.window_drag()** and interactive gaps **.no_window_drag()**; actual controls already keep their presses.
**opencode-rune** uses exactly this in **apps/desktop/src/lib.rs** and computes variants in **shell/view/chrome.rs**:
~~~rust
.titlebar(Titlebar::new(TITLEBAR_H))
.chrome(Chrome {
    full_size_content: true,
    traffic_lights: Some((20.0, 25.0)),
    drag_regions: true,
})
~~~
There is no separate Rune “unified NSToolbar” switch to rely on; this full-size-content titlebar is the supported native style.
## 7. Headless testing

### CLI

Debug builds always include tooling; release builds need Rune's **tooling** feature. Full syntax: **crates/rune/src/tooling/args.rs** (**HELP**).
~~~sh
~/.cargo/bin/cargo run -p app -- \
  --snap /tmp/notion.png --scene loaded --size 1280x800 --scale 2 --theme dark
~/.cargo/bin/cargo run -p app -- \
  --script crates/app/scripts/editor.json \
  --snap /tmp/editor.png --tree /tmp/editor.json --settle
~/.cargo/bin/cargo run -p app -- --list-scenes
~~~
- **--scene NAME** applies the matching **AppSpec::scenes** state mutation.
- **--snap PATH** renders offscreen; **--at SECONDS** chooses virtual time (default end).
- **--tree PATH** writes the element tree with animated values.
- **--script FILE.json** replays timestamped events. **--frames N --fps 60 --out DIR** dumps frames.
- **--settle** settles layout callbacks before snapshot/tree.
- **on_ready** is skipped unless **--realtime** is present, so scenes/scripts must not depend on network/startup workers.
Script examples (**tooling/script.rs**, **headless_run.rs**):
~~~json
[
  {"t": 0.0, "type": "tap", "key": "quick-find"},
  {"t": 0.1, "type": "type", "text": "Roadmap", "every": 0.02},
  {"t": 0.4, "type": "key", "name": "Down", "repeat": true},
  {"t": 0.7, "type": "key", "name": "bracketleft", "cmd": true},
  {"t": 1.4, "type": "ime", "preedit": "か", "cursor": [0, 3]},
  {"t": 1.5, "type": "ime", "commit": "家"},
  {"t": 1.8, "type": "mark", "name": "done"}
]
~~~
Events have **t** seconds. **key** addresses an element's visible centre; **x**,**y** uses window points. Types include **move**, **down**, **up**, **tap**/**click**, **secondary-click**, **double-click**, **triple-click**, **drag**, **type**, **key**, **key-up**, **scroll**, **wheel**, **fling**, **paste**, **ime**, **drag_files**, **drop_files**, **focus**, **menu**, **menu-pick**, **file-dialog** and **mark**. Modifier fields are **cmd**, **shift**, **alt**, **ctrl**, **logo**. **repeat: true** marks key auto-repeat. **{"key":"row","wait_s":2}** waits for an element before the following keyed event. Use **--at mark:done** to capture at a mark.
### Runtime test API

Construction (**runtime.rs**):
~~~rust
pub fn new(
    state: S, view: fn(&S, &mut Cx<S>) -> El,
    viewport: (f32, f32), env: Env
) -> Self;
pub fn with_text(
    state: S, view: fn(&S, &mut Cx<S>) -> El,
    viewport: (f32, f32), env: Env, text: TextSystem
) -> Self;
~~~
Core calls:
~~~rust
pub fn frame(&mut self, dt: f64) -> bool; // dt seconds, not absolute time
pub fn find(&self, key: &str) -> Option<(f32, f32)>;
pub fn presented(&self, key: &str) -> Option<([f32; 4], f32)>;
pub fn elements(&self) -> Vec<ElementInfo>;
pub fn pointer_move(&mut self, x: f32, y: f32);
pub fn pointer_down(&mut self, x: f32, y: f32); pub fn pointer_up(&mut self, x: f32, y: f32);
pub fn key(&mut self, ev: KeyEvent); pub fn repeat_key(&mut self, ev: KeyEvent);
pub fn key_up(&mut self, ev: KeyEvent) -> bool; pub fn ime(&mut self, ev: Ime);
pub fn paste(&mut self, text: impl Into<String>); pub fn paste_content(&mut self, content: ClipboardContent);
pub fn update(&mut self, f: impl FnOnce(&mut S, &mut Tx));
pub fn update_if(&mut self, f: impl FnOnce(&mut S, &mut Tx) -> bool) -> bool;
~~~
There is no built-in **Runtime::type_text** or **Runtime::click** helper. Type characters as individual **Key::Text(c.to_string())** events and click with down/up, then call **frame**:
~~~rust
let mut rt = Runtime::new(State::default(), view, (800.0, 600.0), Env::new(true, 1.0));
rt.frame(0.0);
let (x, y) = rt.find("quick-find").unwrap();
rt.pointer_down(x, y); rt.pointer_up(x, y); rt.frame(0.0);
for c in "Roadmap".chars() {
    rt.key(KeyEvent { key: Key::Text(c.to_string()), mods: Mods::default() });
    rt.frame(1.0 / 60.0);
}
rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
rt.frame(1.0 / 60.0);
assert!(rt.find("page-roadmap").is_some());
~~~
Use **Runtime::text_flow**, **text_offset_at**, **text_line** and **presented** for geometry goldens. The in-memory clipboard (**rune::clipboard::memory()**) plus **rt.use_clipboard(&board)** avoids OS clipboard dependencies; see **examples/rich-clipboard/src/main.rs** tests.
## 8. opencode-rune patterns worth porting

The reference checkout is read-only. These are patterns, not dependencies Notion Rune should inherit wholesale.
### Sidebar

Files:
- **apps/desktop/src/shell/view/sidebar.rs**
- **apps/desktop/src/shell/view/sidebar/rows.rs**
- **apps/desktop/src/shell/view/sidebar/recent\*.rs**
**sidebar.rs** uses a narrow **el().key("sidebar")**, a pinned inner surface, spring-driven width/offset, and **rune::region_with("sidebar-contents", inputs, ...)** to avoid rebuilding the list for open/peek animation. **contents_region** includes only actual untracked inputs: theme/generation/dark, chrome, locale, plugin surface versions, keymap version, surface width and peek visibility.
**rows.rs::session_row** is the compact row model to copy:
~~~rust
row().key(key)
    .role("button").label(r.session.title.clone())
    .w_full().h(28.0).pl(start).pr(4.0).gap(8.0).center_y()
    .radius(6.0)
    .focus_inset(p)
    .hover(if r.active { Color::TRANSPARENT } else { p.hover })
    .on_press_tx(move |s: &mut App, tx| s.open(&open, tx))
    .child(text(r.session.title.clone())
        .font(UI_MED)
        .color(if r.active { p.text } else { p.faint })
        .grow(1.0).shrink().truncate())
~~~
**action_row** in **sidebar.rs** demonstrates a useful stacked hover treatment: two **.pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))** variants in one sized parent, toggled with **.group_opacity**, so keyboard shortcuts appear without a view rebuild. **.hover_group_focus()** makes the same treatment respond to keyboard focus. For Notion's hover **+**/handle, this is preferable to storing hover booleans per row.
### Tabs

Files:
- **apps/desktop/src/shell/view/tab_strip.rs**
- **vendor/rune/crates/rune-kit/src/shell/tab_strip.rs** (the reusable component in our Rune checkout)
**tab_strip.rs** maps stable tab UIDs to **TabSlot**s, uses **TabStrip::lazy_tabs** so only shown tabs build, and attaches actions by ID. The same tab element is used in vertical and horizontal layouts and **.matched(...)** carries it between them. Selection happens on pointer down for mouse; hover prefetches; reorder callbacks map back to stable indices at build time. Notion should copy stable IDs, per-tab history/state and lazy construction, not the reference's large tear-out machinery.
~~~rust
TabStrip::new(key, orientation).lazy_tabs(slots, build_item)
    .active(current.as_deref()).on_select(select).on_close(close)
    .matched_prefix(Some("shell-tab")).build(kit);
~~~
### Command palette

Files:
- **features/switcher/src/view.rs**
- **features/switcher/src/lib.rs** (open/close state machine)
- **features/switcher/src/band.rs**
- **features/switcher/src/entries.rs**
**view.rs** builds a full-window scrim plus a top-centered dialog, a **single_line** **text_input**, and grouped results. Keyboard navigation stays in the field via **on_input_key**; **active_descendant** points to the highlighted option.
Two performance techniques matter:
1. **memo_row** uses a semantic hash, not the whole query/list generation. It includes highlight ranges only when those ranges change, current age string, selected state, theme and row-specific badges.
2. **band.rs** builds only rows near the viewport (plus the highlighted row), replacing skipped rows with exact-height spacers. Its **on_scroll_offset** watcher wakes the app only when it leaves the built band.
For Notion's smaller result count, **virtual_rows** is usually simpler. Use the reference's semantic memo version either way. The field construction is directly reusable:
~~~rust
text_input(&s.query, UI)
    .key("switcher-input")
    .single_line()
    .grow(1.0).shrink().min_w(0.0)
    .color(p.text)
    .placeholder(placeholder, p.text.alpha(p.text.a * 0.5))
    .caret(p.text, p.selection)
    .active_descendant(format!("sw-{active}"))
~~~
### Theme and palette

Files:
- **crates/opencode-ui/src/palette.rs**
- **crates/opencode-ui/src/themes.rs**
- **apps/desktop/assets/theme.json**, **apps/desktop/assets/themes.json**
**Pal** is a resolved semantic token struct (background layers, text/muted/faint, icon variants, borders, hover/pressed, raised/floating/overlay shadows, selection and code colors). **pal(dark)** builds once per **(theme, generation, dark, srgb, contrast)**; **kit(p)** builds the matching rune-kit theme. **region_with** includes **(p.theme, p.generation, p.dark)** where needed. JSON is embedded with **include_str!**, so there is no runtime theme file I/O in the view.
~~~rust
let p = palette::pal(cx.system_dark());
let card = el().fill(p.bg_base).elevate(p.floating).radius(12.0);
let cached = rune::region_with("sidebar", (p.theme, p.generation, p.dark), || sidebar(s, p));
~~~
Notion should use the same idea: **Pal::light()**/**Pal::dark()** or a cached **pal(cx.system_dark())**, semantic names, shadow arrays, and explicit generation/theme inputs in memos. Do not scatter raw hex values through rows.
### Toasts

Files:
- **crates/opencode-ui/src/toast/mod.rs**, **state.rs**, **view.rs**
- **apps/desktop/src/shell/chrome/status_toast.rs**
State and rendering are separate. **show**/**say** deduplicate on meaningful content, announce with **LiveRegion**, and schedule timeout through **Tx::wake_at**; **poll** advances expiry, and **visibility** pauses timers while hidden. **view** pins a 320 pt stack 32 pt from the right and 48 pt from the bottom (16 pt margins when narrow), stacks at most two cards behind the front one, spreads on hover/focus, and animates offset/scale/opacity without rebuilding the whole shell. Desktop actions such as Undo are host-defined payloads, keeping the generic toast engine independent.
~~~rust
let toast = card.key(format!("status-toast-{id}")).w(320.0)
    .pin(None, None, Some(32.0), Some(bottom))
    .offset(0.0, -lift).offset_motion(MOVE)
    .scale(scale).scale_motion(scale_motion)
    .opacity(if visible { 1.0 } else { 0.0 }).opacity_motion(FADE);
~~~
For Notion's undo/offline/read-only toasts, copy this split: explicit toast state/events, timer due times in state, and a small root overlay. Do not run a permanent 5-second timer when the stack is empty.
### memo / Tracked / region in practice

- **sidebar.rs::contents_region**: isolate a stable sidebar from animation state with **region_with**.
- **features/switcher/src/view.rs::memo_row**: narrow per-row semantic versions.
- **apps/desktop/src/shell/app_state.rs** and **opencode-kernel** slots: state clusters store **Tracked\<T\>** cells, read through regions and written through mutable access.
- **crates/opencode-ui/src/toast/view.rs**: uses **rune::memo::layout_size**/**layout_with** from inside a component builder when no **Cx** is available.
These avoid full-tree rebuilds while retaining normal **El** trees; they are not alternative retained widget objects.
### Browser embedding: actual reference implementation (not WKWebView)

The current **opencode-rune-ref** **does not contain WKWebView code**. Its **crates/browser-pane** is a CEF sidecar client, not a WKWebView wrapper:
- **crates/browser-pane/README.md**: local Unix-socket protocol to **apps/browser-engine**.
- **crates/browser-pane/src/surface.rs**: **BrowserHost::surface_el** returns a normal focusable Rune element and uses **crate::frame::draw(...)** for the native/shared surface. **on_layout_tx** updates viewport/scale with **tx.live_only()**; pointer/wheel/key handlers forward events.
- **apps/desktop/src/plugin_host/native/browser\***: main-thread host integration and wakers into app state.
The relevant pattern for Notion is the thread boundary: native browser objects and native-surface creation stay on the main thread, layout sends dimensions, and background replies enter state through **Waker**/**AppHandle**. For the spec's **separate login NSWindow + WKWebView**, implement that with the workspace's **objc2** crates on the main thread; there is no verified WKWebView snippet in this reference to copy. Keep cookie extraction off the UI thread where possible and pass only sanitized completion/error messages into Rune.
## 9. Building an unsigned macOS .app

Entry point: **vendor/rune/scripts/mac-app**, a wrapper for **scripts/mac_app_install.py**; detailed contract: **vendor/rune/scripts/mac-app.md**.
~~~sh
~/.cargo/bin/cargo build --release -p app
vendor/rune/scripts/mac-app \
  --name "Notion Rune" \
  --id com.wanner.notionrune \
  --exe notion-rune \
  --bin target/release/notion-rune \
  --no-rune-ready
~~~
This installs **~/Applications/Notion Rune.app** with:
- **Contents/MacOS/notion-rune**
- **Contents/Info.plist** (**CFBundleIdentifier=com.wanner.notionrune**, **CFBundleExecutable=notion-rune**, **LSMinimumSystemVersion=13.0**, high-resolution enabled)
- optional **Contents/Resources/icon.icns** via **--icon path/to/icon.icns**
Ad-hoc signing is the default: **codesign --force --sign - \<bundle\>**. **MAC_APP_SIGN** selects another identity; if that signing fails, the script falls back to ad hoc. It does not add Hardened Runtime, timestamp or entitlements and is not notarizable.
**--no-rune-ready** skips the replacement readiness receipt requirement. Without it, the app must implement Rune's ready-receipt protocol within 15 seconds. The installer stages beside the live bundle, takes an install lock, asks a running app to quit, atomically exchanges bundles, launches, and rolls back on failure. Arguments after **--** are passed to the app. Use **--only-relaunch** to update without opening a closed app, or **--bundle 'path/to/Notion Rune.app'** to install an already signed bundle unchanged.
**opencode-rune-ref/apps/desktop/scripts/bundle.sh** shows the minimal wrapper pattern: set **BUNDLE_ID**, then call **scripts/mac-app --name ... --id ... --exe ... --bin ... --icon ...**. Notion should use bundle ID **com.wanner.notionrune** from the spec.
