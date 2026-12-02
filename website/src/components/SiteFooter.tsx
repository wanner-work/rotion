import LINKS from '@/constants/LINKS'

interface Props {
  version: string
  measuredAt: string
}

export default function SiteFooter({ version, measuredAt }: Props) {
  return (
    <footer className="grid gap-6 border-t border-line py-10 md:grid-cols-12">
      <div className="flex items-center gap-2.5 md:col-span-3">
        <img src="./icon.png" alt="" width={20} height={20} />
        <span className="text-caption font-semibold">Notion (Rune)</span>
      </div>
      <dl className="grid grid-cols-2 gap-4 font-mono text-mono sm:grid-cols-4 md:col-span-6">
        <div>
          <dt className="text-fg-3">Version</dt>
          <dd className="text-fg-2">{version}</dd>
        </div>
        <div>
          <dt className="text-fg-3">Built with</dt>
          <dd className="text-fg-2">
            <a
              className="underline decoration-line-strong underline-offset-4 hover:text-fg hover:decoration-fg-2"
              href={LINKS.rune}
            >
              Rune
            </a>{' '}
            by Anomaly
          </dd>
        </div>
        <div>
          <dt className="text-fg-3">Inspired by</dt>
          <dd className="text-fg-2">
            <a
              className="underline decoration-line-strong underline-offset-4 hover:text-fg hover:decoration-fg-2"
              href={LINKS.opencodeRune}
            >
              opencode-rune
            </a>
          </dd>
        </div>
        <div>
          <dt className="text-fg-3">Measured</dt>
          <dd className="text-fg-2">{measuredAt}</dd>
        </div>
      </dl>
      <div className="flex gap-5 text-caption md:col-span-3 md:justify-end">
        <a className="text-fg-2 hover:text-fg" href={LINKS.repository}>
          GitHub
        </a>
        <a
          className="text-fg-2 hover:text-fg"
          href={`${LINKS.repository}/releases`}
        >
          Releases
        </a>
        <span className="text-fg-3">MIT licence</span>
      </div>
      <div className="flex max-w-[760px] flex-col gap-2 text-caption text-fg-3 md:col-span-12">
        <p>
          Provided as is, without warranty of any kind. You use Notion (Rune)
          entirely at your own risk; we take no responsibility for lost data,
          damage or any other consequences of using it.
        </p>
        <p>
          Independent project. Not affiliated with, endorsed by or sponsored by
          Notion Labs, Inc. Notion is a trademark of Notion Labs, Inc.
        </p>
      </div>
    </footer>
  )
}
