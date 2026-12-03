import type { ReactNode } from 'react'

interface Props {
  src: string
  alt: string
  children?: ReactNode
}

// The app screenshot (2880 × 1800) in a window frame. Width and height are
// set so the browser reserves the space before the image arrives. Children
// are laid over the screenshot (other views, click spots), under the drawn-on
// traffic lights.
export default function AppFrame({ src, alt, children }: Props) {
  return (
    <figure className="relative overflow-hidden rounded-xl bg-surface shadow-frame">
      <img
        src={src}
        alt={alt}
        width={2880}
        height={1800}
        className="block h-auto w-full"
        decoding="async"
      />
      {children}
      <span
        aria-hidden
        className="pointer-events-none absolute top-[1.5%] left-[1.22%] flex w-[3.7%] justify-between"
      >
        <span className="aspect-square w-[28%] rounded-pill bg-[#ff5f57]" />
        <span className="aspect-square w-[28%] rounded-pill bg-[#febc2e]" />
        <span className="aspect-square w-[28%] rounded-pill bg-[#28c840]" />
      </span>
    </figure>
  )
}
