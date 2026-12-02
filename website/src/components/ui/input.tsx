// Fetched from beUI (beui.dev/components/motion/input) and restyled to
// DESIGN.md: bg fill, 1 px line, md radius, mono text. The error shake and
// success check are removed (the page only uses a read-only field); the right
// slot has a fixed width so nothing moves when its label changes.
import { useId, type InputHTMLAttributes, type ReactNode } from 'react'
import { cn } from '@/lib/utils'

export interface InputProps extends InputHTMLAttributes<HTMLInputElement> {
  label?: string
  rightIcon?: ReactNode
}

export function Input({
  label,
  rightIcon,
  className,
  id: idProp,
  ...rest
}: InputProps) {
  const reactId = useId()
  const id = idProp ?? reactId

  return (
    <div className={cn('flex flex-col gap-2', className)}>
      {label ? (
        <label htmlFor={id} className="text-caption font-medium text-fg-2">
          {label}
        </label>
      ) : null}
      <div className="relative flex h-11 items-center rounded-md border border-line bg-bg transition-colors focus-within:border-line-strong">
        <input
          id={id}
          className={cn(
            'h-full w-full min-w-0 bg-transparent pl-3.5 font-mono text-mono text-fg outline-none',
            rightIcon ? 'pr-24' : 'pr-3.5'
          )}
          {...rest}
        />
        {rightIcon ? (
          <span className="absolute inset-y-0 right-0 flex w-20 items-center justify-center border-l border-line">
            {rightIcon}
          </span>
        ) : null}
      </div>
    </div>
  )
}
