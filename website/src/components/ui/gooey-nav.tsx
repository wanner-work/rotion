import { motion, useReducedMotion, useSpring, useTransform } from 'motion/react'
// Fetched from Rare UI (rareui.com, gooey-nav) and adapted: no Next.js router
// (plain anchors), restyled to DESIGN.md (surface-2 capsule, fg for the active
// segment with a dark label), and `active` may be -1 so the bar starts as
// one closed capsule. It only changes on click, so it never shifts on scroll.
import {
  useEffect,
  useId,
  useState,
  type ComponentProps,
  type CSSProperties,
  type ReactNode
} from 'react'
import { cn } from '@/lib/utils'

const SPRING = { type: 'spring', stiffness: 200, damping: 28, mass: 1 } as const
const NECK_BREAK = 0.22
const NECK_H = 100
const BAR = 'bg-surface-2'
const BAR_TEXT = 'text-surface-2'
const ACTIVE = '#f5f5f5'
const ACTIVE_LABEL = '#0a0a0a'
const RADIUS = 16
const SEPARATION = 10

export interface GooeyNavItem {
  label: string
  href: string
}

export interface GooeyNavProps extends Omit<ComponentProps<'nav'>, 'onChange'> {
  items: GooeyNavItem[]
  value?: number
  defaultValue?: number
  onChange?: (index: number) => void
}

function neckPath(gap: number, span: number) {
  if (!Number.isFinite(gap) || !Number.isFinite(span) || gap <= 0 || span <= 0)
    return ''
  const waist = NECK_H * (1 - gap / (span * NECK_BREAK))
  if (waist <= 0) return ''
  const start = span - gap
  const mid = start + gap / 2
  return `M${start} 0 Q${mid} ${NECK_H - waist} ${span} 0 L${span} ${NECK_H} Q${mid} ${waist} ${start} ${NECK_H} Z`
}

interface SegmentProps {
  gap: number
  span: number
  hasSeam: boolean
  leftFill: string
  rightFill: string
  reduced: boolean
  radii: Record<string, number>
  className?: string
  style?: CSSProperties
  children: ReactNode
}

function Segment({
  gap,
  span,
  hasSeam,
  leftFill,
  rightFill,
  reduced,
  radii,
  className,
  style,
  children
}: SegmentProps) {
  const marginLeft = useSpring(gap, SPRING)
  const gradientId = `gooey-neck-${useId().replace(/:/g, '')}`

  useEffect(() => {
    if (reduced) marginLeft.jump(gap)
    else marginLeft.set(gap)
  }, [gap, marginLeft, reduced])

  const d = useTransform(marginLeft, (g) => neckPath(g, span))

  return (
    <motion.li
      className={cn('relative', className)}
      style={{ ...style, marginLeft }}
      initial={false}
      animate={radii}
      transition={reduced ? { duration: 0 } : SPRING}
    >
      {hasSeam && (
        <svg
          aria-hidden
          width={span}
          viewBox={`0 0 ${span} ${NECK_H}`}
          preserveAspectRatio="none"
          className={cn(
            'pointer-events-none absolute top-0 right-full h-full',
            BAR_TEXT
          )}
        >
          <defs>
            <linearGradient id={gradientId} x1="0" x2="1">
              <stop offset="0" stopColor={leftFill} />
              <stop offset="1" stopColor={rightFill} />
            </linearGradient>
          </defs>
          <motion.path d={d} fill={`url(#${gradientId})`} />
        </svg>
      )}
      {children}
    </motion.li>
  )
}

export function GooeyNav({
  items,
  value,
  defaultValue = -1,
  onChange,
  className,
  ...props
}: GooeyNavProps) {
  const reduced = useReducedMotion() ?? false
  const [uncontrolled, setUncontrolled] = useState(defaultValue)
  const active = value ?? uncontrolled

  const open = (seam: number) =>
    seam === 0 ||
    seam === items.length ||
    seam - 1 === active ||
    seam === active
  const fill = (i: number) => (i === active ? ACTIVE : 'currentColor')

  return (
    <nav className={cn('inline-block', className)} {...props}>
      <ul className="flex items-center">
        {items.map((item, i) => {
          const isActive = i === active
          return (
            <Segment
              key={item.href}
              gap={i === 0 ? 0 : open(i) ? SEPARATION : -1}
              span={SEPARATION}
              hasSeam={i > 0}
              leftFill={fill(i - 1)}
              rightFill={fill(i)}
              reduced={reduced}
              radii={{
                borderTopLeftRadius: open(i) ? RADIUS : 0,
                borderBottomLeftRadius: open(i) ? RADIUS : 0,
                borderTopRightRadius: open(i + 1) ? RADIUS : 0,
                borderBottomRightRadius: open(i + 1) ? RADIUS : 0
              }}
              className={cn(
                BAR,
                isActive ? 'transition-colors duration-300' : 'transition-none'
              )}
              style={{ backgroundColor: isActive ? ACTIVE : undefined }}
            >
              <a
                href={item.href}
                aria-current={isActive ? 'location' : undefined}
                className={cn(
                  'flex h-8 items-center px-3.5 text-caption font-medium whitespace-nowrap',
                  isActive
                    ? 'transition-colors duration-300'
                    : 'text-fg-2 transition-none hover:text-fg'
                )}
                style={isActive ? { color: ACTIVE_LABEL } : undefined}
                onClick={() => {
                  if (value === undefined) setUncontrolled(i)
                  onChange?.(i)
                }}
              >
                {item.label}
              </a>
            </Segment>
          )
        })}
      </ul>
    </nav>
  )
}
