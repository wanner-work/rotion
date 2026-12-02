import type AppMeasurement from '@/interfaces/AppMeasurement'

export default interface Metric {
  key: keyof AppMeasurement
  label: string
  hint: string
  unit: 'MB' | 'ms' | 'count' | 'percent'
  less: string
}
