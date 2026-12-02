import CheckList from '@/components/CheckList'
import ShiftDemo from '@/components/ShiftDemo'

export default function Shifts() {
  return (
    <section id="problem" className="border-t border-line py-20 md:py-24">
      <div className="grid gap-16 lg:grid-cols-12 lg:gap-12">
        <div className="flex flex-col gap-6 lg:col-span-5">
          <h2 className="text-h2">The official app arrives in pieces.</h2>
          <p className="text-lead text-fg-2">
            The window opens, then the sidebar fills in, then a banner, then the
            images, and every step pushes what is already there. You aim for
            something and it moves. You start reading and the paragraph drops a
            line. On launch, on every page switch, in every database view.
          </p>
          <CheckList
            items={[
              {
                title: 'Laid out first',
                text: 'Rotion knows the size of every block before it draws the first frame.'
              },
              {
                title: 'Local copy',
                text: 'Pages you have opened come from a local copy and update in the background.'
              },
              {
                title: 'No late arrivals',
                text: 'No banners, no upsells, no late sidebar.'
              }
            ]}
          />
        </div>
        <div className="lg:sticky lg:top-28 lg:col-span-7 lg:self-start">
          <ShiftDemo />
        </div>
      </div>
    </section>
  )
}
