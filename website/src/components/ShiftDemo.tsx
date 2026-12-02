import type { CSSProperties } from 'react'
import { cn } from '@/lib/utils'

const anim = (name: string): CSSProperties => ({ animationName: name })

// A Notion page loading in pieces (keyframes ld-* in style.css): the cursor
// keeps aiming for "Open" while a cover, a banner, a wider sidebar and a
// database block push it away. Transforms and opacity only, inside a clipped
// box, so the website itself never shifts.
export default function ShiftDemo() {
  const bar = 'h-2 rounded-pill bg-line-strong'

  return (
    <figure className="flex flex-col gap-3">
      <figcaption className="flex items-center justify-between font-mono text-mono">
        <span className="flex items-center gap-2 text-fg">
          <span className="size-1.5 rounded-pill bg-fg-3" />
          Notion, loading a page
        </span>
        <span className="flex items-center gap-2 text-fg-3">
          Layout shifts
          <span className="relative inline-block w-3 text-right text-accent">
            {[0, 1, 2, 3, 4].map((count) => (
              <span
                key={count}
                className={cn('ld', count > 0 && 'absolute inset-0')}
                style={anim(`ld-count-${count}`)}
              >
                {count}
              </span>
            ))}
          </span>
        </span>
      </figcaption>

      <div className="relative h-[420px] overflow-hidden rounded-lg border border-line bg-surface">
        <div className="flex h-8 items-center gap-1.5 border-b border-line px-3">
          <span className="size-2.5 rounded-pill bg-line-strong" />
          <span className="size-2.5 rounded-pill bg-line-strong" />
          <span className="size-2.5 rounded-pill bg-line-strong" />
        </div>

        <div
          className="ld absolute inset-x-0 top-8 bottom-0"
          style={anim('ld-frame')}
        >
          <div
            className="ld absolute inset-y-0 left-0 w-[104px] origin-left border-r border-line bg-bg/40"
            style={anim('ld-sidebar-bg')}
          />
          <div
            className="ld absolute top-4 left-3 flex flex-col gap-3"
            style={anim('ld-sidebar-items')}
          >
            <span className={cn(bar, 'w-16')} />
            <span className={cn(bar, 'w-20')} />
            <span className={cn(bar, 'w-14')} />
            <span className={cn(bar, 'w-[72px]')} />
            <span className={cn(bar, 'w-12')} />
          </div>

          <div
            className="ld absolute top-1/2 left-[calc(50%+52px)] size-5 -translate-1/2 rounded-pill border-2 border-line-strong border-t-fg-2"
            style={anim('ld-spinner')}
          />

          <div
            className="ld absolute inset-y-0 right-5 left-[120px]"
            style={anim('ld-content-x')}
          >
            <div
              className="ld absolute inset-x-0 top-4 flex h-7 items-center gap-2 rounded-sm bg-surface-2 px-3"
              style={anim('ld-banner')}
            >
              <span className="size-2 rounded-pill bg-accent" />
              <span className={cn(bar, 'w-36 bg-fg-3')} />
            </div>
            <div
              className="ld absolute inset-x-0 top-4 h-[72px] rounded-sm bg-[linear-gradient(120deg,#2a2a2a,#1c1c1c)]"
              style={anim('ld-cover')}
            />
            <div
              className="ld absolute inset-x-0 top-6 flex flex-col gap-2.5"
              style={anim('ld-text')}
            >
              <span className="h-3.5 w-2/5 rounded-pill bg-fg-2" />
              <span className={cn(bar, 'mt-2 w-full')} />
              <span className={cn(bar, 'w-11/12')} />
              <span className={cn(bar, 'w-3/4')} />
            </div>
            <div
              className="ld absolute inset-x-0 top-[118px] flex flex-col gap-0 overflow-hidden rounded-sm border border-line"
              style={anim('ld-table')}
            >
              {[0, 1, 2].map((row) => (
                <div
                  key={row}
                  className="flex h-[18px] items-center gap-3 border-b border-line px-2 last:border-b-0"
                >
                  <span className={cn(bar, 'h-1.5 w-1/3')} />
                  <span className="h-1.5 w-10 rounded-pill bg-fg-3/50" />
                </div>
              ))}
            </div>
            <div
              className="ld absolute top-[118px] left-0"
              style={anim('ld-button')}
            >
              <span
                className="ld flex h-[30px] w-24 items-center justify-center rounded-sm bg-accent font-mono text-[11px] text-on-accent"
                style={anim('ld-button-press')}
              >
                Open
              </span>
            </div>
          </div>

          <div className="absolute top-0 left-[120px]">
            <span
              className="ld absolute top-[208px] left-[40px] size-9 rounded-pill border-2 border-[#ff5f57]"
              style={anim('ld-miss-1')}
            />
            <span
              className="ld absolute top-[244px] left-[68px] size-9 rounded-pill border-2 border-[#ff5f57]"
              style={anim('ld-miss-2')}
            />
            <svg
              aria-hidden
              viewBox="0 0 16 16"
              className="ld absolute top-0 left-0 size-[18px] text-fg [--ld-x0:320px]"
              style={anim('ld-cursor')}
            >
              <path
                d="M2 1.5v11.5l3.2-3 2.3 5 2-0.9-2.3-4.9h4.3z"
                fill="currentColor"
                stroke="#0a0a0a"
                strokeWidth="1"
              />
            </svg>
          </div>
        </div>
      </div>
    </figure>
  )
}
