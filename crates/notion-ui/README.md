# notion-ui

Shared appearance, block metrics and controls for Notion Rune. The widgets return
ordinary `rune::El` values. App state owns selection, search, focus and commands.

## Theme and type

In a view, use `let p = Pal::from_cx(cx);` (or `Pal::from_env(env)`).
The light and dark palettes are compiled from [assets/theme.json](assets/theme.json)
and parsed once per appearance in memory. Use Rune’s default sRGB blending.
`p.selection` is the translucent blue block halo; `p.text_selection` is the
stronger text highlight. For inline annotations use `p.notion_color("brown")`
or `p.notion_color("brown_background")`; for tags use `p.color_pair("brown")`.
Unknown colors use the default ink or transparent fill.

Pass `notion_ui::style::CHROME_FONTS` as `AppSpec::fonts` to use the variable
Inter shipped with the Rune OpenCode theme (its OFL license is alongside the
font). `TextStyles::CHROME_SMALL`, `CHROME` and `CHROME_LARGE` use the named
Inter family at 12, 13 and 14 points; `CHROME_MEDIUM` is a heavier 13.
The editor’s named **System Font** resolves through Core Text to the macOS
system UI face (SF Pro). `TextStyles::CODE` uses Rune’s `Family::SystemMono`
(SF Mono on modern macOS). Leave the native sans/mono slots at
`("Inter", "ui-monospace")` so mono spans share that mono family.
`Tx::set_font_families` changes the default slots; it does not replace
explicitly named styles. System faces are not bundled. In a live window Rune
loads them with its font worker, and updates layout when they arrive. With
system fonts disabled the editor falls back to available app fonts.

`EditorMetrics` holds logical point dimensions. Page width, indent and
padding are applied by the caller; e.g. draw quotes using `TextStyles::QUOTE`,
`QUOTE_BORDER` and `QUOTE_PADDING_LEFT`. See
[Editor text geometry](../../docs/rune-text-layout.md) for a tested example
that measures and paints rich text using the very same layout allocation.

## Controls

- `popover` builds the surface. Add a search field with `input(...).on_edit(...)`
  and items with `menu_list(p, items, highlighted, handler)`. `MenuAction` reports
  a highlighted or chosen result index, or dismissal. Use stable entry IDs.
  If an editor or search field retains focus, pass its event to `menu_key` in
  `on_key_preview`; otherwise the list handles its own focused keys. Position
  the surface with Rune’s normal anchoring API. The host controls filtering,
  visible result count, scrolled placement and restoring focus.
- `sidebar_row` takes `SidebarRow { title, title_loading, depth, selected, icon, chevron, actions }`
  plus an open closure. Use `disclosure` for a separate toggle target. The
  trailing actions appear on hover or keyboard focus.
- `tab_item`, `icon_button`, `kbd`, `pill` and `toast` are independent. Toasts
  take an optional action element. Press callbacks get `&mut S, &mut Tx`; they
  may dispatch work through the app’s own worker channels.

## Icons

Chrome icons come from the vendored Lucide set: `notion_ui::icons::ic(&icons::NAME, size, color)`.
Use them instead of Unicode glyphs; see [ICONS.md](ICONS.md) for the full
catalog, sizes and the glyph → icon mapping for the editor.

## Gallery

From the workspace root:

```sh
cargo run -p notion-ui --example gallery
cargo run -p notion-ui --example gallery -- --snap /tmp/gallery-light.png --theme light --scale 2
cargo run -p notion-ui --example gallery -- --snap /tmp/gallery-dark.png --theme dark --scale 2
cargo test -p notion-ui
```

The gallery is offline. Change tabs, expand the sidebar, or open the block
library with its button or ⌘/. Filter the list, move with arrow keys, select
with Enter/Tab, and close with Escape. It only changes example state.
