import SectionHead from '@/components/SectionHead'
import {
  Card,
  CardDescription,
  CardHeader,
  CardTitle
} from '@/components/ui/card'
import type AppMeasurement from '@/interfaces/AppMeasurement'
import formatValue from '@/methods/formatValue'

interface Props {
  notion: AppMeasurement
  rune: AppMeasurement
}

export default function Problems({ notion, rune }: Props) {
  const cards = [
    {
      stat: String(notion.processes),
      unit: 'processes',
      versus: `Rotion: ${rune.processes}`,
      title: 'Electron.',
      text: `A web page in its own Chromium, using ${formatValue(notion.memoryMB, 'MB')} of memory.`
    },
    {
      stat: formatValue(notion.readyMs, 'ms'),
      unit: 'busy after launch',
      versus: `Rotion: ${formatValue(rune.readyMs, 'ms')}`,
      title: 'Open is not ready.',
      text: 'The window is quick. Its contents keep loading long after.'
    },
    {
      stat: 'AI',
      unit: 'in every corner',
      versus: 'Rotion: none',
      title: 'Prompts you did not ask for.',
      text: 'AI buttons and hints everywhere, even when you just want to write.'
    }
  ]

  return (
    <section className="border-t border-line py-20 md:py-24">
      <SectionHead title="Heavy, slow to settle, and full of prompts." />
      <div className="mt-14 grid overflow-hidden rounded-lg border border-line md:grid-cols-3">
        {cards.map((card, index) => (
          <Card
            key={card.title}
            className={
              index > 0
                ? 'rounded-none border-0 border-t border-line md:border-t-0 md:border-l'
                : 'rounded-none border-0'
            }
          >
            <CardHeader className="items-baseline justify-start gap-3 pb-6">
              <span className="tabular text-[56px] leading-none font-semibold tracking-[-0.04em] text-fg">
                {card.stat}
              </span>
              <span className="text-caption text-fg-3">{card.unit}</span>
            </CardHeader>
            <CardTitle>{card.title}</CardTitle>
            <CardDescription>{card.text}</CardDescription>
            <p className="mt-auto pt-4 font-mono text-mono text-accent">
              {card.versus}
            </p>
          </Card>
        ))}
      </div>
    </section>
  )
}
