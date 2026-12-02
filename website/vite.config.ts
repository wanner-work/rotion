import { existsSync, readFileSync } from 'node:fs'
import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

// The version shown on the page, baked in at build time so the text never
// changes after the first paint: APP_VERSION if set, else the workspace
// version in ../Cargo.toml (present when the whole repository is checked out,
// as on Vercel with Root Directory = website).
function appVersion(): string {
  if (process.env.APP_VERSION) return process.env.APP_VERSION
  const cargo = new URL('../Cargo.toml', import.meta.url)
  if (!existsSync(cargo))
    throw new Error('Set APP_VERSION or build inside the repository')
  const text = readFileSync(cargo, 'utf8')
  const version = /\[workspace\.package\][^[]*?version\s*=\s*"([^"]+)"/.exec(
    text
  )?.[1]
  if (!version)
    throw new Error('No [workspace.package] version in ../Cargo.toml')
  return version
}

export default defineConfig({
  base: './',
  define: { __APP_VERSION__: JSON.stringify(appVersion()) },
  plugins: [tailwindcss(), react({ compiler: true })],
  resolve: { tsconfigPaths: true }
})
