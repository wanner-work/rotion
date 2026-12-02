<p align="center">
  <a href="https://notion-rune.wanner.work">
    <img src="docs/assets/readme.png" alt="Notion (Rune): Notion, without the jumping around." width="100%">
  </a>
</p>

<h1 align="center">Notion (Rune)</h1>

<p align="center">
  An unofficial Notion client for macOS, written in Rust.<br>
  No Electron, no layout shifts, no AI in your way.
</p>

<p align="center">
  <a href="https://notion-rune.wanner.work"><b>Website</b></a> ·
  <a href="https://github.com/wanner-work/notion-rune/releases/latest"><b>Download</b></a> ·
  <a href="DEVELOPMENT.md">Development</a>
</p>

---

- **Instant.** The first frame is drawn right away, pages come from a local copy.
- **Steady.** Pages are laid out before they are drawn, so nothing jumps while it loads.
- **Small.** Under 20 MB to download, one process, a fraction of the memory.
  The [measured numbers](https://notion-rune.wanner.work/#numbers) are on the website.
- **Private.** No telemetry. It talks to Notion for your workspace and to GitHub for updates.

Requires macOS 13 or later on Apple Silicon. Download the `.dmg`, drag the app into
Applications and sign in with your Notion account. It keeps itself up to date.

Built with [Rune](https://github.com/anomalyco/rune) by Anomaly, heavily inspired by
[opencode-rune](https://github.com/anomalyco/opencode-rune).

> [!NOTE]
> An independent project, not affiliated with, endorsed by or sponsored by Notion Labs, Inc.
> Notion is a trademark of Notion Labs, Inc. It uses Notion's internal, undocumented API,
> which can change at any time. Provided as is under the [MIT licence](LICENSE), and used
> entirely at your own risk.
