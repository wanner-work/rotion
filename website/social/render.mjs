// Renders the social image (public/og.png) and the README image
// (../docs/assets/readme.png) from the HTML templates in this folder, with the
// numbers from src/data/benchmark.json. Run: pnpm images
import { readFileSync, writeFileSync, mkdirSync, rmSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { chromium } from 'playwright'

const here = dirname(fileURLToPath(import.meta.url))
const data = JSON.parse(
  readFileSync(join(here, '../src/data/benchmark.json'), 'utf8')
)
const mb = (v) =>
  v >= 1000
    ? `${(v / 1024).toFixed(1)} GB`
    : v < 100
      ? `${v.toFixed(1)} MB`
      : `${Math.round(v)} MB`
const values = {
  download: mb(data.rune.downloadMB),
  memory: mb(data.rune.memoryMB),
  processes: String(data.rune.processes),
  ready: `${(data.rune.readyMs / 1000).toFixed(1)} s`
}

const jobs = [
  {
    template: 'social.html',
    width: 1200,
    height: 630,
    scale: 1,
    out: join(here, '../public/og.png')
  },
  {
    template: 'readme.html',
    width: 1280,
    height: 720,
    scale: 2,
    out: join(here, '../../docs/assets/readme.png')
  }
]

const browser = await chromium.launch()
for (const job of jobs) {
  const base = readFileSync(join(here, 'base.html'), 'utf8')
    .replaceAll('{{W}}', job.width)
    .replaceAll('{{H}}', job.height)
  let html = readFileSync(join(here, job.template), 'utf8').replace(
    '{{BASE}}',
    base
  )
  for (const [key, value] of Object.entries(values))
    html = html.replaceAll(`{{${key}}}`, value)
  const page = join(here, `.render-${job.template}`)
  writeFileSync(page, html)
  const tab = await browser.newPage({
    viewport: { width: job.width, height: job.height },
    deviceScaleFactor: job.scale
  })
  await tab.goto(`file://${page}`)
  await tab.waitForLoadState('networkidle')
  mkdirSync(dirname(job.out), { recursive: true })
  await tab.screenshot({ path: job.out })
  rmSync(page)
  console.log(`wrote ${job.out}`)
}
await browser.close()
