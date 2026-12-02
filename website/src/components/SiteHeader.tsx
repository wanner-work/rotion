import DownloadButton from '@/components/DownloadButton'
import { GooeyNav } from '@/components/ui/gooey-nav'

interface Props {
  sections: { label: string; href: string }[]
}

export default function SiteHeader({ sections }: Props) {
  return (
    <header className="relative z-40 md:sticky md:top-0 border-b border-line bg-bg/80 backdrop-blur-md">
      <div className="mx-auto flex h-16 max-w-page items-center justify-between gap-6 px-4 sm:px-6">
        <a href="#top" className="flex items-center gap-2.5">
          <img src="./icon.png" alt="" width={24} height={24} />
          <span className="text-caption leading-tight font-semibold tracking-tight">
            Rotion
          </span>
        </a>
        <div className="flex items-center gap-4">
          <GooeyNav items={sections} className="hidden md:inline-block" />
          <DownloadButton size="md" label="Download" />
        </div>
      </div>
    </header>
  )
}
