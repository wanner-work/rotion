// Fetched from beUI (beui.dev/components/motion/button/base) and restyled to
// DESIGN.md: an orange primary, a bordered secondary and a quiet text link.
// The press sound, ripple and press scale are removed; hover changes colour.
import type { AnchorHTMLAttributes, ButtonHTMLAttributes } from 'react'
import { cn } from '@/lib/utils'

export type ButtonVariant = 'primary' | 'secondary' | 'link'
export type ButtonSize = 'md' | 'lg'

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant
  size?: ButtonSize
}

export interface ButtonLinkProps extends AnchorHTMLAttributes<HTMLAnchorElement> {
  variant?: ButtonVariant
  size?: ButtonSize
}

const VARIANT_CLASS: Record<ButtonVariant, string> = {
  primary:
    'rounded-md bg-accent text-on-accent font-semibold hover:bg-accent-hover',
  secondary:
    'rounded-md border border-line bg-surface-2 text-fg font-medium hover:border-line-strong',
  link: 'text-fg-2 font-medium hover:text-fg'
}

const SIZE_CLASS: Record<ButtonVariant, Record<ButtonSize, string>> = {
  primary: {
    md: 'h-8 px-3 text-caption gap-1.5',
    lg: 'h-11 px-5 text-body gap-2'
  },
  secondary: {
    md: 'h-8 px-3 text-caption gap-1.5',
    lg: 'h-11 px-5 text-body gap-2'
  },
  link: { md: 'text-caption gap-1.5', lg: 'text-body gap-2' }
}

const BASE =
  'inline-flex shrink-0 items-center justify-center whitespace-nowrap select-none transition-colors disabled:pointer-events-none disabled:opacity-50'

export function Button({
  variant = 'primary',
  size = 'md',
  className,
  type = 'button',
  ...rest
}: ButtonProps) {
  return (
    <button
      type={type}
      className={cn(
        BASE,
        VARIANT_CLASS[variant],
        SIZE_CLASS[variant][size],
        className
      )}
      {...rest}
    />
  )
}

export function ButtonLink({
  variant = 'primary',
  size = 'md',
  className,
  ...rest
}: ButtonLinkProps) {
  return (
    <a
      className={cn(
        BASE,
        VARIANT_CLASS[variant],
        SIZE_CLASS[variant][size],
        className
      )}
      {...rest}
    />
  )
}
