import { ButtonLink } from '@/components/ui/button'
import useDownloadUrl from '@/hooks/useDownloadUrl'

interface Props {
  size?: 'md' | 'lg'
  label?: string
  icon?: boolean
}

export default function DownloadButton({
  size = 'lg',
  label = 'Download for macOS',
  icon = true
}: Props) {
  const url = useDownloadUrl()

  return (
    <ButtonLink href={url} size={size}>
      {icon ? (
        <svg
          aria-hidden
          viewBox="0 0 16 16"
          className={size === 'lg' ? 'size-4' : 'size-3.5'}
          fill="none"
          stroke="currentColor"
          strokeWidth="1.75"
          strokeLinecap="round"
          strokeLinejoin="round"
        >
          <path d="M8 2.5v8M4.5 7 8 10.5 11.5 7M3 13.5h10" />
        </svg>
      ) : null}
      {label}
    </ButtonLink>
  )
}
