import AppFrame from '@/components/AppFrame'
import DownloadButton from '@/components/DownloadButton'
import { ButtonLink } from '@/components/ui/button'
import LINKS from '@/constants/LINKS'

interface Props {
  version: string
  downloadMB: string
}

export default function Hero({ version, downloadMB }: Props) {
  return (
    <section id="top" className="relative pt-20 pb-20 md:pt-28 md:pb-24">
      <div
        aria-hidden
        className="hero-grid absolute inset-x-0 top-0 h-[720px]"
      />
      <div className="relative mx-auto flex max-w-[860px] flex-col items-center text-center">
        <h1 className="text-hero">
          Your Notion workspace,
          <br />
          without the jumping around.
        </h1>
        <p className="mt-6 max-w-[620px] text-lead text-fg-2">
          An unofficial, native Mac app for your Notion workspace, written in
          Rust and not affiliated with Notion Labs. No Electron, no layout
          shifts, no AI in your way.
        </p>
        <div className="mt-10 flex flex-col items-center gap-3 sm:flex-row">
          <DownloadButton />
          <ButtonLink
            href={LINKS.repository}
            variant="link"
            size="lg"
            className="px-4"
          >
            Read the source →
          </ButtonLink>
        </div>
        <p className="mt-5 flex flex-wrap justify-center gap-x-2 font-mono text-mono text-fg-3">
          {[
            `v${version}`,
            downloadMB,
            'macOS 13+',
            'Apple Silicon',
            'No telemetry'
          ].map((item, index) => (
            <span key={item} className="whitespace-nowrap">
              {index > 0 ? '· ' : ''}
              {item}
            </span>
          ))}
        </p>
      </div>
      <div className="relative mt-16 md:mt-20">
        <AppFrame
          src="./screens/showcase.webp"
          alt="Rotion with a launch plan page open: sidebar with favourites, teamspaces and private pages, four tabs, headings, to-dos, a callout and a toggle."
        />
      </div>
    </section>
  )
}
