# Editor text geometry

Shape during a Rune **view or setup callback** with
`rune::text::measure::with_text_system` (also `rune_text::measure::with_text_system`).
Rune lends that window’s actual shaper and caches. Elsewhere, including input handlers
and workers, the same function uses a thread-local fallback. Keep the returned
`TextLayout` in the editor; a handler can then hit-test or move the caret synchronously.
It is reference-counted on the UI thread, not a cross-thread message.

Both sides must agree on the **final content width after padding**, scale, direction,
style, rich spans, and wrap policy. This example uses fixed width, greedy line breaks
and word breaking. Run it with `cargo test --doc -p notion-ui`.

```rust
use notion_ui::TextStyles;
use rune::{Cx, Direction, El, Env, Runtime, Span, col, rich};
use rune::text::{RichLayoutOptions, TextLayout, parley::Affinity};
use rune::text::measure::{with_text_system, wrap_width_px};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct State {
    measured: RefCell<Option<TextLayout>>,
}
fn view(state: &State, cx: &mut Cx<State>) -> El {
    let content = "Notes on typography: café, 東京, and wrapped lines.";
    let mut bold = Span::new(0, 5);
    bold.weight = Some(600.0);
    let spans = vec![bold];
    let width = 148.0;
    let scale = cx.env().scale;
    let options = RichLayoutOptions::new().direction(Direction::Ltr).wrap_anywhere();
    let layout = with_text_system(|ts| {
        ts.layout_rich_with(content, &spans, TextStyles::BODY, scale,
                            Some(wrap_width_px(width, scale)), options)
    });
    *state.measured.borrow_mut() = Some(TextLayout::Single(layout));
    col().padding(12.0).child(
        rich(content, spans).key("block").w(width).font(TextStyles::BODY)
            .dir(Direction::Ltr).wrap_anywhere().wrap_greedy()
    )
}
let mut rt = Runtime::new(State::default(), view, (300.0, 280.0), Env::new(false, 2.0));
rt.frame(0.0);
let painted = rt.text_flow("block").unwrap();
let stored = rt.state.measured.borrow();
let measured = stored.as_ref().unwrap();
// Both the line breaks and the actual cached allocation match.
assert!(Rc::ptr_eq(measured.single().unwrap(), painted.layout.single().unwrap()));
let flow = measured.view();
let hit = flow.hit(20.0, 10.0); // layout-local device pixels
let caret = flow.caret(hit.index, hit.side, 2.0);
let window_x = painted.origin[0] + caret.x0 as f32 / painted.scale;
assert!(window_x >= painted.origin[0]);
assert!(!flow.range_boxes(0, 5, false).is_empty());
let second = flow.move_line_strict(0, Affinity::Downstream, true, None).unwrap();
// second.2 is the target x to keep through later moves, including into another block.
assert!(second.0 > 0);
for line in measured.single().unwrap().lines() {
    let _bytes = line.text_range();
    let _line_box = (line.metrics().block_min_coord, line.metrics().block_max_coord);
    for run in line.runs() {
        for cluster in run.visual_clusters() {
            let _cluster_geometry = (cluster.text_range(), cluster.visual_offset(), cluster.advance());
        }
    }
}
```

`move_line_strict` returns `None` at either block edge. Use `edge_line_hit(goal_x, first)`
on the neighbour. Retain the affinity at a soft wrap. Byte offsets are UTF-8, not CRDT
counters. Include both `rune::text::font_epoch()` and the **window-local**
`with_text_system(|ts| ts.layout_epoch())` alongside text, spans, style, physical wrap
width and scale in the block cache key. The latter changes when a worker-loaded SF
or fallback face actually arrives. Keep caches per window. A glyph's rasterized ink may extend outside the caret's line box.

For verification, headless tests use `Runtime::text_flow(key)`. In an event handler,
`tx.text_flow(key, |s: &mut State, painted, tx| { /* … */ })` delivers the same snapshot
after the event and before the view commit. The snapshot owns a cheap reference to the
retained layout; no second shaping pass. Origin is Rune’s **hit-test origin** in logical
window points. Convert a window coordinate to layout pixels with
`(window_point - origin) * scale`. Raster snapping, fractional paint offsets and matched
flight effects are outside this read. It is not a visibility/occlusion test. Missing,
unmounted, rotated, secure, positioned, shared-run text and input fields return
`None`. Elided layouts use displayed bytes. The example describes a normal rich block;
inline Rune elements, pills, paragraph mode, truncation or other shaping options need
matching layout inputs of their own.
