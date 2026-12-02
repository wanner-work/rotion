import CopyCommand from '@/components/CopyCommand'
import { ButtonLink } from '@/components/ui/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
  DialogTrigger
} from '@/components/ui/dialog'
import LINKS from '@/constants/LINKS'
import type Benchmark from '@/interfaces/Benchmark'

interface Props {
  benchmark: Benchmark
}

export default function MethodDialog({ benchmark }: Props) {
  const steps = [
    [
      'Launch',
      `Each app is quit, launched once as a warm-up that is not counted, then launched and quit ${benchmark.rune.runs} more times. The table shows the median.`
    ],
    [
      'First window',
      'Time from the launch request until the app has a window of normal size on screen.'
    ],
    [
      'Ready',
      'Time until all of the app’s processes together stay under 5 % of one CPU core for a full second. Loading, rendering and syncing all count as busy.'
    ],
    [
      'Memory',
      'Physical footprint of every process inside the app bundle, the number Activity Monitor shows as Memory, taken 10 seconds after ready.'
    ],
    [
      'Sizes',
      'The installed .app on disk, and the current Apple Silicon .dmg from each app’s official download (Notion’s from its own update feed).'
    ]
  ]

  return (
    <Dialog>
      <DialogTrigger className="self-start text-caption font-medium text-fg-2 hover:text-fg">
        How this was measured →
      </DialogTrigger>
      <DialogContent onOpenAutoFocus={(event) => event.preventDefault()}>
        <DialogHeader>
          <DialogTitle>How this was measured</DialogTitle>
          <DialogDescription>
            Both apps signed in, on {benchmark.machine.chip} with{' '}
            {benchmark.machine.memoryGB} GB and macOS {benchmark.machine.macos},
            on {benchmark.measuredAt}.
          </DialogDescription>
        </DialogHeader>
        <dl className="px-6">
          {steps.map(([term, text]) => (
            <div
              key={term}
              className="grid gap-1 border-b border-line py-4 sm:grid-cols-[112px_1fr] sm:gap-6"
            >
              <dt className="text-caption font-semibold text-fg">{term}</dt>
              <dd className="text-caption text-fg-2">{text}</dd>
            </div>
          ))}
        </dl>
        <div className="flex flex-col gap-4 p-6">
          <CopyCommand command={LINKS.command} />
          <ButtonLink href={LINKS.script} variant="link" className="self-start">
            Read the script on GitHub →
          </ButtonLink>
        </div>
      </DialogContent>
    </Dialog>
  )
}
