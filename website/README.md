# Website

The landing page for Notion (Rune). Vite, React and Tailwind on top of
[wanner-work/vite-starter](https://github.com/wanner-work/vite-starter). The
brief (reference, tokens, layout) is in [DESIGN.md](DESIGN.md).

```sh
pnpm install
pnpm dev        # http://localhost:5173
pnpm build      # static site in dist/ (relative paths, host it anywhere)
pnpm lint && pnpm format
```

## Data

- **Numbers** come from `src/data/benchmark.json`. Regenerate them on a quiet
  Mac with both apps installed, signed in and quit: `../scripts/benchmark`
  (`RUNS=10` for more launches). Nothing on the page is typed in by hand.
- **App screenshots** in `public/screens/` are rendered from the headless
  `showcase` scenes (a made-up workspace, `app/src/showcase_scene.rs`):
  `../scripts/website-screens`.
- **Download button** resolves the newest `.dmg` of the latest GitHub release
  at runtime and falls back to the releases page.

## Images

`pnpm images` renders the social image (`public/og.png`, 1200 × 630) and the
repository's README image (`../docs/assets/readme.png`) from the HTML templates
in `social/`, with the numbers from `src/data/benchmark.json`. Run it after a
new benchmark or new screenshots.

## Deployment

Vercel project `wanner-work/notion-rune`, connected to this repository,
Root Directory `website`, domain notion-rune.wanner.work. Pushes to `main`
that touch `website/` or `Cargo.toml` deploy to production (`vercel.json`
holds the build settings and cache headers).

## Components

Button and Input from beUI, Card and Dialog from shadcn/ui, Nav from Rare UI,
all in `src/components/ui/` and restyled to the tokens in
`src/styles/style.css`. That folder is excluded from the one-component-per-file
lint rules because the generated primitives export several parts per file.
