interface Props {
  src: string
  alt: string
}

// The app screenshot (2880 × 1800) in a window frame. Width and height are
// set so the browser reserves the space before the image arrives.
export default function AppFrame({ src, alt }: Props) {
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
      <span
        aria-hidden
        className="absolute top-[1.75%] left-[1.35%] flex w-[3.7%] justify-between"
      >
        <span className="aspect-square w-[28%] rounded-pill bg-[#ff5f57]" />
        <span className="aspect-square w-[28%] rounded-pill bg-[#febc2e]" />
        <span className="aspect-square w-[28%] rounded-pill bg-[#28c840]" />
      </span>
    </figure>
  )
}
