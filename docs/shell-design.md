# Shell design brief (binding for the app shell)

The user finds the current shell (sidebar, tab strip, titlebar, page frame, quick find, DB view chrome, onboarding)
not modern enough. Target: the look of opencode-rune. Reference screenshots (READ them):
- /Users/jonas/Development/wanner-work/opencode-rune-ref/docs/assets/app-hero-light.png
- /Users/jonas/Development/wanner-work/opencode-rune-ref/docs/assets/app-hero-dark.png
- /Users/jonas/Development/wanner-work/opencode-rune-ref/docs/assets/showcase-appearance.png
and its source (apps/desktop/src/shell, workspace, surfaces; crates/opencode-ui: panel_chrome.rs, tab.rs, popover/, toast/,
palette.rs, style.rs, themes.rs; vendor/rune/themes/opencode) for exact radii, borders, paddings, colors, shadows.

## Patterns to adopt
1. **Window base + floating panels.** The window background (base layer, slightly tinted, e.g. #f7f7f7 light / #111 dark)
   shows as a thin gutter (~6 pt) around all content. Content lives in **rounded panels** (radius ~10–12 pt) with a
   **1 px hairline border** (subtle, ~8% ink) and the raised surface colour (white light / #1a1a1a dark). The page
   (editor) is one panel; the sidebar is either its own panel or sits directly on the base layer like opencode's left
   strip — pick what looks best, but the page panel must be a rounded bordered card with gutter on all sides.
2. **Titlebar row = tab row.** No separate grey titlebar band. Traffic lights left, then compact icon buttons
   (sidebar toggle, search), then tabs: each tab is a pill (radius 8) with a small page icon/emoji + truncated title; the
   active tab has a soft filled background, inactive ones are plain text with muted colour; thin vertical separators
   between inactive tabs; "+" icon button after the tabs. Close "x" only on hover/active.
3. **Panel header**: inside the page panel, a header row with breadcrumb (icon + "Workspace / Page"), and right-aligned
   icon actions (e.g. more-horizontal, sync/offline status). Hairline under it only when scrolled (optional).
4. **Sidebar**: dense rows (28 pt), 13 pt Inter, Lucide icons 16 pt muted, chevron appears on hover left of icon (Notion
   style), selected row = soft filled pill (radius 6), section labels small (11–12 pt) muted, workspace switcher at top
   as a compact row with a rounded-square avatar (initial or emoji) + name + chevrons-up-down. Hover actions (+, ...)
   right-aligned, only on hover. Bottom: small status row (sync / offline), settings/log out in the workspace menu.
5. **Popovers / quick find / menus**: rounded 12, hairline border, soft large shadow, search field at top with search
   icon, results rows 32 pt with icon + title + muted path, keyboard hint footer with kbd chips — like opencode's palette.
6. **Toasts**: bottom-centre or bottom-right floating pill/card, radius 10, border + shadow, icon + text + action.
7. **Onboarding**: centered card (radius 14, border) on the base layer, app mark, title, subtitle, primary button
   (dark/ink filled like opencode's send button, not saturated blue), secondary token section collapsed behind a
   "Use a token instead" link.
8. **Typography/colour**: Inter for chrome, 13 pt default; muted text ~55% ink; accent used sparingly (selection,
   focus rings, links). Light and dark must both look right.
9. Subtle motion: hover backgrounds fade (rune motion tokens), tab switch, popover appear spring.

The editor content inside the page panel keeps Notion metrics (708 pt column centered in the panel).
