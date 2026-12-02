// Fetched from shadcn/ui (ui.shadcn.com/docs/components/card) and restyled to
// DESIGN.md: surface fill, 1 px line, lg radius, 24 px padding, no shadow.
import type { ComponentProps } from 'react'
import { cn } from '@/lib/utils'

function Card({ className, ...props }: ComponentProps<'article'>) {
  return (
    <article
      data-slot="card"
      className={cn(
        'flex flex-col gap-3 rounded-lg border border-line bg-surface p-6',
        className
      )}
      {...props}
    />
  )
}

function CardHeader({ className, ...props }: ComponentProps<'header'>) {
  return (
    <header
      data-slot="card-header"
      className={cn('flex items-center justify-between gap-4', className)}
      {...props}
    />
  )
}

function CardTitle({ className, ...props }: ComponentProps<'h3'>) {
  return (
    <h3
      data-slot="card-title"
      className={cn('text-h3 text-fg', className)}
      {...props}
    />
  )
}

function CardDescription({ className, ...props }: ComponentProps<'p'>) {
  return (
    <p
      data-slot="card-description"
      className={cn('text-body text-fg-2', className)}
      {...props}
    />
  )
}

function CardFooter({ className, ...props }: ComponentProps<'footer'>) {
  return (
    <footer
      data-slot="card-footer"
      className={cn(
        'mt-auto flex items-center gap-3 border-t border-line pt-4 font-mono text-mono text-fg-2',
        className
      )}
      {...props}
    />
  )
}

export { Card, CardDescription, CardFooter, CardHeader, CardTitle }
