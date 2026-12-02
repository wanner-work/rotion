import { clsx, type ClassValue } from 'clsx'
import { extendTailwindMerge } from 'tailwind-merge'

// The type scale in style.css replaces Tailwind's; tell tailwind-merge that
// text-caption and friends are font sizes, not colours, so text-on-accent and
// text-caption can sit on the same element.
const twMerge = extendTailwindMerge({
  extend: {
    classGroups: {
      'font-size': [
        { text: ['hero', 'h2', 'h3', 'lead', 'body', 'caption', 'mono'] }
      ]
    }
  }
})

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs))
}
