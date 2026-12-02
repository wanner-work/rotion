import type AppMeasurement from '@/interfaces/AppMeasurement'
import type Metric from '@/interfaces/Metric'
import { cn } from '@/lib/utils'
import compareValues from '@/methods/compareValues'
import formatValue from '@/methods/formatValue'

interface Props {
  metric: Metric
  notion: AppMeasurement
  rune: AppMeasurement
}

export default function MetricRow({ metric, notion, rune }: Props) {
  const a = Number(notion[metric.key] ?? 0)
  const b = Number(rune[metric.key] ?? 0)
  const max = Math.max(a, b) || 1
  const comparison = compareValues(a, b, metric.less)
  const [factor, ...rest] = comparison.text.split(' ')

  return (
    <div
      role="row"
      className="grid grid-cols-2 border-t border-line md:grid-cols-[1.2fr_1fr_1fr_0.8fr]"
    >
      <div
        role="rowheader"
        className="col-span-2 px-6 pt-5 md:col-span-1 md:py-5"
      >
        <p className="text-body font-medium text-fg">{metric.label}</p>
        <p className="text-caption text-fg-3">{metric.hint}</p>
      </div>
      {[
        { value: a, bar: 'bg-fg-3', name: 'Notion', cell: '' },
        {
          value: b,
          bar: 'bg-accent',
          name: 'Notion (Rune)',
          cell: 'bg-accent/[0.04]'
        }
      ].map((item) => (
        <div role="cell" key={item.name} className={cn('px-6 py-5', item.cell)}>
          <p className="mb-1.5 font-mono text-mono text-fg-3 md:hidden">
            {item.name}
          </p>
          <p className="tabular text-lead font-medium text-fg">
            {formatValue(item.value, metric.unit)}
          </p>
          <div className="mt-2 h-1 w-full overflow-hidden rounded-pill bg-surface-2">
            <div
              className={cn('h-full rounded-pill', item.bar)}
              style={{ width: `${Math.max((item.value / max) * 100, 1.5)}%` }}
            />
          </div>
        </div>
      ))}
      <div
        role="cell"
        className="col-span-2 flex items-baseline gap-2 px-6 pb-5 md:col-span-1 md:flex-col md:items-end md:justify-center md:gap-0 md:py-5"
      >
        <span
          className={cn(
            'tabular text-h3 font-semibold',
            comparison.better ? 'text-accent' : 'text-fg-3'
          )}
        >
          {comparison.better || factor.endsWith('×') ? factor : comparison.text}
        </span>
        <span className="text-caption text-fg-3">
          {comparison.better || factor.endsWith('×') ? rest.join(' ') : ''}
        </span>
      </div>
    </div>
  )
}
