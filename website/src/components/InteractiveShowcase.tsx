import { useState } from 'react'
import AppFrame from '@/components/AppFrame'
import SHOWCASE from '@/constants/SHOWCASE'
import { cn } from '@/lib/utils'

// The hero screenshot, clickable: the tabs and the sidebar switch between real
// renders of the other pages, the toggle on the launch plan opens and closes.
// Every view is stacked in the same fixed-size frame and only fades, so the
// page never shifts.
export default function InteractiveShowcase() {
  const [view, setView] = useState('launch')
  const [toggleOpen, setToggleOpen] = useState(true)
  const screen = view === 'launch' && !toggleOpen ? 'launch-closed' : view

  return (
    <div>
      <AppFrame
        src={SHOWCASE.screens.launch}
        alt="Rotion with a launch plan page open: sidebar with favourites, teamspaces and private pages, four tabs, headings, to-dos, a callout and a toggle."
      >
        {Object.entries(SHOWCASE.screens)
          .filter(([key]) => key !== 'launch')
          .map(([key, src]) => (
            <img
              key={key}
              src={src}
              alt=""
              aria-hidden
              width={2880}
              height={1800}
              decoding="async"
              className={cn(
                'pointer-events-none absolute inset-0 h-full w-full transition-opacity duration-200 motion-reduce:transition-none',
                key === screen ? 'opacity-100' : 'opacity-0'
              )}
            />
          ))}
        {SHOWCASE.hotspots
          .filter(({ target }) => target !== 'toggle' || view === 'launch')
          .map(({ label, target, box }) => (
            <button
              key={label}
              type="button"
              aria-label={label}
              aria-pressed={target === 'toggle' ? toggleOpen : target === view}
              onClick={() =>
                target === 'toggle'
                  ? setToggleOpen((open) => !open)
                  : setView(target)
              }
              className="absolute cursor-pointer rounded-sm transition-colors hover:bg-fg/5 focus-visible:outline-1 focus-visible:outline-line-strong"
              style={{
                left: `${box[0]}%`,
                top: `${box[1]}%`,
                width: `${box[2]}%`,
                height: `${box[3]}%`
              }}
            />
          ))}
      </AppFrame>
      <p className="mt-4 text-center font-mono text-mono text-fg-3">
        Click the tabs, the sidebar or the toggle. Every view is a real Rotion
        render.
      </p>
    </div>
  )
}
