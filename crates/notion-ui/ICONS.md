# Icons

Rotion draws chrome icons from the vendored **Lucide** set (v1.84.0,
ISC — see [assets/icons/lucide/LICENSE](assets/icons/lucide/LICENSE)). They are
real SVG strokes, not font glyphs, so they stay crisp at 1×/2× and take the
surrounding text colour.

## Use

```rust
use notion_ui::icons;

icons::ic(&icons::FILE_TEXT, 16.0, pal.text_muted) // El, already tinted
rune::icon(&icons::PLUS, 14.0).color(pal.text)     // same thing, explicit
```

The element colour is the icon colour. Use `pal.text` for an active control,
`pal.text_muted` for ordinary chrome, `pal.text_faint` for quiet affordances
(tab close, empty-state art) and `pal.accent`/`pal.danger` for emphasis.
Every chrome icon draws with the same line weight, `icons::STROKE_PT` (1.25 pt),
at any size: `ic()` sets `icon_stroke_scale` from the size so a 12 pt and a
24 pt icon look equally heavy. Do not override it per call site. A one-off
`rune::Icon` (spinner, filled star) applies
`icons::stroke_scale(size, ICON.view, its_stroke_width)` itself.

Suggested sizes, matching Notion's chrome:

| Place | Size |
|---|---|
| Sidebar page icon, menu item icon | 16 |
| Sidebar actions (+ / more), tab close | 12–14 |
| Disclosure chevron | 14 (13 inside 18 pt hit target) |
| Breadcrumb / inline label | 13–14 |
| Quick-find search field | 17 |
| Keycap icons | 12 |
| Empty-state art | 24 |

A one-off icon can stay a `rune::Icon` literal; recurring chrome should use a
static from this module.

## Add an icon

1. Download the SVG into `crates/notion-ui/assets/icons/lucide/`:
   ```sh
   curl -O https://unpkg.com/lucide-static@1.84.0/icons/<name>.svg
   ```
   Move it into that directory. Keep the upstream name (`trash-2.svg`).
2. Regenerate the Rust module:
   ```sh
   python3 crates/notion-ui/scripts/gen-icons.py
   ```
   It strips the root `<svg>`, wraps the shapes in a group with
   `fill="none" stroke="currentColor" stroke-width="1.75"` and round joins
   (`ic()` rescales that to `STROKE_PT` on screen),
   sets `view: 24.0`, and writes [src/icons.rs](src/icons.rs) plus the
   `icons::ALL` table. The file is checked in; do not edit it by hand.
3. Use `icons::YOUR_NAME` (the file name upper-cased, `-` → `_`).
4. When upgrading the set, replace the SVGs, bump the version in
   [assets/icons/lucide/README.md](assets/icons/lucide/README.md) and in this
   file, then rerun the script.

## Available statics

All names are `notion_ui::icons::<NAME>`; `icons::ALL` lists them at runtime
(for the gallery grid).

| Group | Statics |
|---|---|
| Navigation | `CHEVRON_LEFT` `CHEVRON_RIGHT` `CHEVRON_UP` `CHEVRON_DOWN` `CHEVRONS_UP_DOWN` `ARROW_LEFT` `ARROW_RIGHT` `ARROW_UP` `ARROW_DOWN` `ARROW_UP_RIGHT` `CORNER_DOWN_LEFT` `PANEL_LEFT` `SIDEBAR` `COLUMNS_2` `HOUSE` `GLOBE` |
| Actions | `PLUS` `MINUS` `X` `CHECK` `SEARCH` `MORE_HORIZONTAL` `MORE_VERTICAL` `GRIP_VERTICAL` `ELLIPSIS` `DOT` `COPY` `UNDO_2` `REDO_2` `REFRESH_CW` `TRASH_2` `ARCHIVE` `LOG_IN` `LOG_OUT` `SETTINGS` |
| Files & pages | `FILE` `FILE_TEXT` `FILE_PLUS` `FOLDER` `FOLDER_OPEN` `IMAGE` `BOOKMARK` `STAR` `LINK` `LINK_2` `EXTERNAL_LINK` `MESSAGE_SQUARE_PLUS` `LOCK` |
| People & workspace | `USER` `USERS` `AT_SIGN` `SMILE` `CALENDAR` `TABLE` `DATABASE` `KEYBOARD` `COMMAND` `PALETTE` |
| Status | `INFO` `CIRCLE_ALERT` `CIRCLE_CHECK` `WIFI_OFF` `CLOUD_OFF` |
| Text & blocks | `TYPE` `HEADING_1` `HEADING_2` `HEADING_3` `HEADING_4` `BOLD` `ITALIC` `UNDERLINE` `STRIKETHROUGH` `CODE` `QUOTE` `LIST` `LIST_ORDERED` `LIST_TODO` `SQUARE` `SQUARE_CHECK` `LIGHTBULB` |

## Glyph → icon mapping (editor)

Apply this in `crates/notion-editor` wherever a Unicode/ASCII glyph stands in
for an icon (`notion-editor` already depends on `notion-ui`, so
`use notion_ui::icons;` works there). Emoji **page icons** and emoji inside
callouts are content: keep them.

| Old glyph / role | Replace with | Notes |
|---|---|---|
| `•` bulleted list marker | `DOT` or a drawn 5 pt filled circle | Notion uses a small disc, not the Lucide outline. `el().size(5.0, 5.0).radius(2.5).fill(pal.text_muted)` matches the app's fallback. |
| `☐` unchecked to-do | `SQUARE` | 16 pt, `pal.text_muted`; checked → `pal.text_faint` if the row is dimmed. |
| `☑` checked to-do | `SQUARE_CHECK` | 16 pt, `pal.accent` for an active check. |
| `▸` / `▾` toggle | `CHEVRON_RIGHT` | Keep one static and `.rotate(0.0)` / `.rotate(std::f32::consts::FRAC_PI_2)` so the transition can animate. `CHEVRON_DOWN` is the same shape for a static open state. |
| `⋮⋮` / `⠿` drag handle | `GRIP_VERTICAL` | 16 pt, `pal.text_faint`; show on row hover. |
| `+` add block / page | `PLUS` | 14–16 pt, `pal.text_muted`. |
| `×` close / dismiss | `X` | 12–14 pt, `pal.text_faint`; hover the target to `pal.text`. |
| `⌄` / `▾` select menu | `CHEVRON_DOWN` | 14 pt. |
| `↗` open externally | `ARROW_UP_RIGHT` or `EXTERNAL_LINK` | Menu rows: 14 pt, `pal.text_muted`. |
| `⋯` more | `MORE_HORIZONTAL` | 14 pt. |
| `▲` / `▼` sort | `ARROW_UP` / `ARROW_DOWN` | 12 pt beside the column label. |

Slash-menu item icons (15–16 pt, `pal.text_muted`):

| Command | Icon |
|---|---|
| Text | `TYPE` |
| Heading 1 / 2 / 3 / 4 | `HEADING_1` / `HEADING_2` / `HEADING_3` / `HEADING_4` |
| Bulleted list | `LIST` |
| Numbered list | `LIST_ORDERED` |
| To-do list | `SQUARE_CHECK` (or `LIST_TODO` for a list with checks) |
| Toggle list | `CHEVRON_RIGHT` |
| Quote | `QUOTE` |
| Code | `CODE` |
| Callout | `LIGHTBULB` |
| Divider | `MINUS` |
| Page / subpage | `FILE_TEXT` |
| Database | `DATABASE` |

Elsewhere in the editor: page fallback `📄` → `FILE_TEXT`; copy → `COPY`;
undo/redo → `UNDO_2`/`REDO_2`; link → `LINK`; comment → `MESSAGE_SQUARE_PLUS`;
image → `IMAGE`; palette/colour → `PALETTE`.

## Verification

```sh
python3 crates/notion-ui/scripts/gen-icons.py
cargo run -p notion-ui --example gallery -- --snap /tmp/icons.png --theme light --scale 2
```

The gallery renders every static in a labelled grid under **ICONS · LUCIDE**.
