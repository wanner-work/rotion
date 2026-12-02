import { useState } from 'react'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'

interface Props {
  command: string
}

export default function CopyCommand({ command }: Props) {
  const [copied, setCopied] = useState(false)

  const copy = () => {
    navigator.clipboard
      .writeText(command)
      .then(() => setCopied(true))
      .catch(() => setCopied(false))
  }

  return (
    <Input
      label="Run it on your Mac"
      value={command}
      readOnly
      rightIcon={
        <Button variant="link" onClick={copy}>
          {copied ? 'Copied' : 'Copy'}
        </Button>
      }
    />
  )
}
