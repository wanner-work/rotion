import { Analytics } from '@vercel/analytics/react'
import Closing from '@/components/Closing'
import Hero from '@/components/Hero'
import Numbers from '@/components/Numbers'
import Problems from '@/components/Problems'
import Shifts from '@/components/Shifts'
import SiteFooter from '@/components/SiteFooter'
import SiteHeader from '@/components/SiteHeader'
import formatValue from '@/methods/formatValue'
import getBenchmark from '@/methods/getBenchmark'

const SECTIONS = [
  { label: 'Problem', href: '#problem' },
  { label: 'Numbers', href: '#numbers' }
]

export default function Application() {
  const benchmark = getBenchmark()
  const downloadMB = formatValue(benchmark.rune.downloadMB ?? 0, 'MB')

  return (
    <>
      <SiteHeader sections={SECTIONS} />
      <main className="mx-auto max-w-page px-4 sm:px-6">
        <Hero version={__APP_VERSION__} downloadMB={downloadMB} />
        <Shifts />
        <Problems notion={benchmark.notion} rune={benchmark.rune} />
        <Numbers benchmark={benchmark} />
        <Closing downloadMB={downloadMB} />
        <SiteFooter
          version={__APP_VERSION__}
          measuredAt={benchmark.measuredAt}
        />
      </main>
      <Analytics />
    </>
  )
}
