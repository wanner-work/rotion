import { useEffect, useState } from 'react'
import LINKS from '@/constants/LINKS'

interface Release {
  assets?: { name: string; browser_download_url: string }[]
}

// Starts with the releases page and swaps in the newest .dmg once GitHub
// answers. Only the href changes, never the visible label.
function useDownloadUrl(): string {
  const [url, setUrl] = useState(LINKS.releases)

  useEffect(() => {
    const controller = new AbortController()
    fetch(LINKS.latestRelease, { signal: controller.signal })
      .then((response) => (response.ok ? response.json() : null))
      .then((release: Release | null) => {
        const dmg = release?.assets?.find((asset) =>
          asset.name.endsWith('.dmg')
        )
        if (dmg) setUrl(dmg.browser_download_url)
      })
      .catch(() => {})
    return () => controller.abort()
  }, [])

  return url
}

export default useDownloadUrl
