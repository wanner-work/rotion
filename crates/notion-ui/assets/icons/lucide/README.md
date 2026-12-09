# Lucide icons

Vendored from [lucide-static](https://unpkg.com/lucide-static) **v1.84.0**
(the official [lucide-icons/lucide](https://github.com/lucide-icons/lucide)
set). SVG bodies are ISC-licensed; see [LICENSE](LICENSE).

The SVG shapes are upstream; the root `stroke-width` is rewritten from 2 to
**1.75** for the lighter Notion-like line. `crates/notion-ui/scripts/gen-icons.py`
turns each into a Rune `Icon`: it strips the root `<svg>`, wraps the shapes
in a group with `fill="none" stroke="currentColor" stroke-width="1.75"`
and round caps/joins, and emits `src/icons.rs` with a `pub static` per icon.
`currentColor` lets Rune paint the icon in the element's `.color(...)`.
`icons::ic()` then rescales the stroke so every icon draws at 1.25 pt on screen,
whatever its size.

To update: replace the SVGs here, bump the version in this file, and rerun the
script. To add an icon: download `https://unpkg.com/lucide-static@1.84.0/icons/<name>.svg`
into this directory and rerun the script.
