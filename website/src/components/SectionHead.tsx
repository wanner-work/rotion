interface Props {
  title: string
  text?: string
}

// Section opener: a large headline with an optional lead next to it on wide
// screens.
export default function SectionHead({ title, text }: Props) {
  return (
    <div className="grid gap-6 lg:grid-cols-12 lg:gap-12">
      <h2 className="text-h2 lg:col-span-7">{title}</h2>
      {text ? (
        <p className="text-lead text-fg-2 lg:col-span-5 lg:pt-1.5">{text}</p>
      ) : null}
    </div>
  )
}
