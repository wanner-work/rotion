import type AppMeasurement from '@/interfaces/AppMeasurement'

export default interface Benchmark {
  notion: AppMeasurement
  rune: AppMeasurement
  machine: { chip: string; memoryGB: number; macos: string }
  measuredAt: string
}
