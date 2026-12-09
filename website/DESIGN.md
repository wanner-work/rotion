# Website design spec

The landing page for Rotion. This file is the brief: the reference in
words, the tokens that replace every library default, and the layout in words.
Build against this file, not against the libraries' defaults.

## Direction

Modern product page for a Mac app, dark, in the direction of t3.codes (the
reference the owner picked). A first, quieter "printed spec sheet" pass (warm
paper, serif) was dropped for being too old-fashioned.

### The reference, described

**t3.codes (T3 Code, a desktop app for coding agents).** Pure black page, white
text, almost no colour. The first screen is centred: a three-line headline in
the system sans (SF Pro on a Mac) at about 76 px, weight 600, tracked tight
(about -0.03em), so the words sit close like a logotype. Under it a two-line
grey subline at 19 px, then one saturated filled button ("Download for
macOS", with an Apple glyph) and a quiet text link with an arrow. Behind the
hero runs a very faint square grid. Floating app icons sit around the
headline at slight angles. Right under the fold is the product itself: a large
screenshot of the app in a dark window frame with a 1 px border and rounded
corners, so the page shows the thing instead of describing it. Every following
section is separated by a full-width 1 px hairline and has a left-aligned
48 px headline, a grey paragraph, and one piece of real UI: a row of
bordered tiles, a diff card, a terminal block in mono. Lists use small green
check marks. Cards are near-black on black with a 1 px dark-grey border and
about 12 px radius, no shadows. The page ends on a centred closing headline
with the same button again, then a one-line footer of small grey links.

**What we take:** black, system type set tight and heavy, centred hero with
one filled button, the real app as the hero image, hairline section breaks,
bordered near-black cards, mono for technical detail, check-mark lists.
**What we change:** no saturated colour at all. Like Notion itself, the
brand is black and white: the accent is plain white (white button, black
text), comparisons are white against mid grey, and the faint grid echoes the
grey construction lines drawn on the app icon (a white tile with the black
logo). The main visual
story is a side-by-side of a page loading with and without layout shifts.
No floating third-party logos, no testimonials.

## Tokens (replace every library default before placing anything)

### Colour

| Token          | Value     | Use                                                                |
| -------------- | --------- | ------------------------------------------------------------------ |
| `bg`           | `#0A0A0A` | page                                                               |
| `surface`      | `#111111` | cards, table, dialog                                               |
| `surface-2`    | `#191919` | raised controls, nav capsule, bars track                           |
| `line`         | `#232323` | 1 px borders and section hairlines                                 |
| `line-strong`  | `#333333` | hover borders, focus rings                                         |
| `fg`           | `#F5F5F5` | primary text                                                       |
| `fg-2`         | `#A3A3A3` | secondary text                                                     |
| `fg-3`         | `#6B6B6B` | captions, labels                                                   |
| `accent`       | `#FFFFFF` | white, like the app icon tile: primary button, Rotion bars, checks |
| `accent-hover` | `#E5E5E5` | primary button hover                                               |
| `on-accent`    | `#0A0A0A` | text on the white button (19:1)                                    |

### Type

System fonts only, so nothing loads and nothing reflows:
`-apple-system, BlinkMacSystemFont, "SF Pro Display", "Inter", "Segoe UI", sans-serif`
and `ui-monospace, "SF Mono", Menlo, monospace`.

| Role    | Size / line height              | Weight | Tracking |
| ------- | ------------------------------- | ------ | -------- |
| hero    | clamp(44px, 6.4vw, 80px) / 1.02 | 600    | -0.035em |
| h2      | clamp(32px, 4vw, 48px) / 1.05   | 600    | -0.03em  |
| h3      | 20 / 1.3                        | 600    | -0.01em  |
| lead    | 19 / 1.55                       | 400    | -0.005em |
| body    | 16 / 1.6                        | 400    | 0        |
| caption | 13 / 1.5                        | 400    | 0        |
| mono    | 12 / 1.4                        | 400    | 0        |

### Radius

`sm 6px` (badges, kbd), `md 10px` (buttons, inputs), `lg 14px` (cards,
dialog), `xl 18px` (the app screenshot frame), `pill 999px` (nav capsule,
version badge). Nothing else.

### Shadow

None, with one exception: the hero screenshot frame gets
`0 0 0 1px line, 0 40px 120px -40px rgb(255 255 255 / 0.08)`, a faint white
glow under the app. Library shadows are removed.

### Spacing

4 px base: 4, 8, 12, 16, 24, 32, 48, 64, 96, 128. Container 1180 px, 24 px
side padding (16 under 640 px). Sections: 128 px top and bottom (96 under
768 px), separated by a full-width 1 px `line` hairline.

### Motion

Opacity, colour and transforms inside fixed-size boxes only, 150 to 250 ms,
`cubic-bezier(0.16, 1, 0.3, 1)`. The layout-shift illustration animates with
transforms inside a clipped, fixed-height frame, so the page's own Cumulative
Layout Shift stays 0. `prefers-reduced-motion` stops all of it.

## Components and where they come from

| Part   | Source              | Restyle                                                                                                 |
| ------ | ------------------- | ------------------------------------------------------------------------------------------------------- |
| Button | beUI `button-base`  | primary: white fill, black text, md radius; secondary: surface-2, 1 px line; link: grey text with arrow |
| Input  | beUI `input`        | read-only command field: bg, 1 px line, md radius, mono                                                 |
| Card   | shadcn `card`       | surface, 1 px line, lg radius, 24 px padding, no shadow                                                 |
| Nav    | Rare UI `gooey-nav` | surface-2 capsule, active segment fg with dark label                                                    |
| Dialog | shadcn `dialog`     | surface, 1 px line, lg radius, black 70 % overlay with blur                                             |

## Layout in words

1. **Header** (sticky, 64 px, bg at 80 % with blur, hairline under it). Left:
   the app icon at 24 px and "Rotion" at 15 px/600. Right: the nav
   capsule (Problem, Numbers, FAQ-less: just two or three anchors), a
   "GitHub" text link and a small primary button "Download".

2. **Hero** (centred, faint grid behind it, masked to fade out at the edges).
   A pill badge "v0.1.2 · Native on Apple Silicon". The headline over three
   lines: "Notion, without / the jumping / around." Subline in fg-2: a native
   Mac app for Notion, in Rust, no Electron, no layout shifts, no AI in your
   way. The white button "Download for macOS" with an Apple glyph, and a
   secondary "View on GitHub". Under them a mono caption: "20 MB · macOS 13+
   · Apple Silicon". Then the real app screenshot (rendered from Rune's own
   scene renderer with demo data) in a window frame with the faint white glow.

3. **Layout shifts** (the main grievance). Left column: kicker, h2 "The
   official app arrives in pieces.", a paragraph, and a check list of what
   Rune does instead. Right column: the side-by-side illustration, two small
   window frames, "Notion" where a banner, an image and the sidebar pop in and
   push the text and the button the cursor was aiming for, and "Notion
   (Rune)" where everything is there in the first frame. A caption says it
   is an illustration.

4. **Three more problems**, a row of three cards: Electron (with measured
   processes and memory), Open is not ready (measured busy time), AI
   everywhere. Each card has a mono stat line at the bottom.

5. **Numbers.** h2 "Measured, not estimated." and a sentence. A card holding
   the table: metric, Notion (version), Rotion (version), comparison.
   Each value has a thin bar (mid grey for Notion, white for Rotion) on a
   surface-2 track. Under it the machine line in mono and "How this was
   measured" which opens the Dialog (method list, the read-only Input with
   the command and a copy button, a link to the script).

6. **Closing.** Centred h2 "20 MB. That's the whole app.", a subline, the
   two buttons again, the requirements caption.

7. **Footer** (hairline above): left "Independent project. Not affiliated with
   Notion Labs, Inc. Notion is a trademark of Notion Labs, Inc."; right
   GitHub, Releases, MIT.

## Rules

- Numbers come from `src/data/benchmark.json`, written by `scripts/benchmark`.
- The download button resolves the newest `.dmg` of the latest GitHub release
  at runtime and falls back to the releases page; its label never changes.
- The page's own Cumulative Layout Shift must be 0 (checked with Playwright).
