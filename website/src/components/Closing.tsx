import DownloadButton from '@/components/DownloadButton'
import { ButtonLink } from '@/components/ui/button'
import LINKS from '@/constants/LINKS'

interface Props {
  downloadMB: string
}

export default function Closing({ downloadMB }: Props) {
  return (
    <section id="download" className="border-t border-line py-20 md:py-24">
      <div className="grid overflow-hidden rounded-xl border border-line bg-surface lg:grid-cols-12">
        <div className="flex flex-col gap-6 p-8 md:p-12 lg:col-span-6">
          <h2 className="text-h2">
            {downloadMB}.
            <br />
            <span className="text-fg-2">That’s the whole app.</span>
          </h2>
          <p className="text-body text-fg-2">
            Free and open source. Signed and notarized by Apple, and it keeps
            itself up to date. Your pages, databases and teamspaces, without the
            browser around them.
          </p>
          <p className="text-body text-fg-2">
            <span className="font-semibold text-fg">No telemetry.</span> Rune
            talks to Notion for your workspace and to GitHub to check for
            updates. Nothing else leaves your Mac.
          </p>
          <div className="mt-2 flex flex-wrap items-center gap-3">
            <DownloadButton />
            <ButtonLink
              href={LINKS.repository}
              variant="link"
              size="lg"
              className="px-3"
            >
              Read the source →
            </ButtonLink>
          </div>
          <p className="mt-auto font-mono text-mono text-fg-3">
            macOS 13 or later · Apple Silicon
          </p>
        </div>
        <div className="relative min-h-[320px] overflow-hidden border-t border-line lg:col-span-6 lg:border-t-0 lg:border-l">
          <img
            src="./screens/showcase-db.webp"
            alt="Notion (Rune) showing a task database with status, owner, area and due date columns."
            width={2880}
            height={1800}
            className="absolute top-10 left-10 w-[920px] max-w-none rounded-lg border border-line"
            decoding="async"
          />
        </div>
      </div>
    </section>
  )
}
