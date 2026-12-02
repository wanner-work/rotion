export default interface AppMeasurement {
  bundle: string
  version: string
  runs: number
  windowMs: number
  readyMs: number
  memoryMB: number
  processes: number
  threads: number
  idleCpuPercent: number
  diskMB: number
  downloadMB: number | null
}
