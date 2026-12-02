interface Props {
  items: { title: string; text: string }[]
}

// Three short facts as ruled rows: a mono key on the left, the sentence next
// to it. Replaces the usual check-mark list.
export default function CheckList({ items }: Props) {
  return (
    <dl className="border-b border-line">
      {items.map((item) => (
        <div
          key={item.title}
          className="grid gap-1 border-t border-line py-4 sm:grid-cols-[140px_1fr] sm:gap-6"
        >
          <dt className="font-mono text-mono text-accent">{item.title}</dt>
          <dd className="text-caption text-fg-2">{item.text}</dd>
        </div>
      ))}
    </dl>
  )
}
