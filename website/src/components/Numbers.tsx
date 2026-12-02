import MethodDialog from '@/components/MethodDialog'
import MetricRow from '@/components/MetricRow'
import SectionHead from '@/components/SectionHead'
import METRICS from '@/constants/METRICS'
import type Benchmark from '@/interfaces/Benchmark'

interface Props {
  benchmark: Benchmark
}

export default function Numbers({ benchmark }: Props) {
  const { notion, rune, machine } = benchmark

  return (
    <section id="numbers" className="border-t border-line py-20 md:py-24">
      <SectionHead
        title="Same Mac, same script, real numbers."
        text={`Both apps launched and quit ${rune.runs} times each by a script in the repository. You can run it on your own Mac.`}
      />

      <div
        role="table"
        aria-label="Notion compared with Notion (Rune)"
        className="mt-12 overflow-hidden rounded-lg border border-line bg-surface"
      >
        <div
          role="row"
          className="hidden grid-cols-[1.2fr_1fr_1fr_0.8fr] font-mono text-mono md:grid"
        >
          <p role="columnheader" className="px-6 py-4 text-fg-3">
            Metric
          </p>
          <p role="columnheader" className="px-6 py-4 text-fg-2">
            Notion {notion.version}
          </p>
          <p
            role="columnheader"
            className="bg-accent/[0.04] px-6 py-4 text-accent"
          >
            Notion (Rune) {rune.version}
          </p>
          <p role="columnheader" className="px-6 py-4 text-right text-fg-3">
            Difference
          </p>
        </div>
        {Object.values(METRICS).map((metric) => (
          <MetricRow
            key={metric.key}
            metric={metric}
            notion={notion}
            rune={rune}
          />
        ))}
      </div>

      <div className="mt-5 flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
        <p className="font-mono text-mono text-fg-3">
          {machine.chip} · {machine.memoryGB} GB · macOS {machine.macos} ·{' '}
          {benchmark.measuredAt} · median of {rune.runs} launches
        </p>
        <MethodDialog benchmark={benchmark} />
      </div>
    </section>
  )
}
