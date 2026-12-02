import type Metric from '@/interfaces/Metric'

export default function formatValue(value: number, unit: Metric['unit']) {
  if (unit === 'ms')
    return value < 1000
      ? `${Math.round(value)} ms`
      : `${(value / 1000).toFixed(1)} s`
  if (unit === 'MB') {
    if (value >= 1000) return `${(value / 1024).toFixed(1)} GB`
    return value < 100 ? `${value.toFixed(1)} MB` : `${Math.round(value)} MB`
  }
  if (unit === 'percent') return `${value.toFixed(1)} %`
  return String(Math.round(value))
}
