interface Comparison {
  text: string
  better: boolean
}

// How Rune compares to Notion for a lower-is-better metric, in plain words.
export default function compareValues(
  notion: number,
  rune: number,
  less: string
): Comparison {
  if (notion <= 0 || rune <= 0 || Math.abs(notion - rune) / notion < 0.05)
    return { text: 'about the same', better: false }
  const ratio = rune < notion ? notion / rune : rune / notion
  const shown = ratio < 10 ? ratio.toFixed(1) : ratio.toFixed(0)
  return rune < notion
    ? { text: `${shown}× ${less}`, better: true }
    : { text: `${shown}× more`, better: false }
}
