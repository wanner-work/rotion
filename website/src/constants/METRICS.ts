import type Metric from '@/interfaces/Metric'

const METRICS: Record<string, Metric> = {
  downloadMB: {
    key: 'downloadMB',
    label: 'Download',
    hint: 'Apple Silicon .dmg',
    unit: 'MB',
    less: 'smaller'
  },
  diskMB: {
    key: 'diskMB',
    label: 'Size on disk',
    hint: 'the installed .app',
    unit: 'MB',
    less: 'smaller'
  },
  windowMs: {
    key: 'windowMs',
    label: 'First window',
    hint: 'from launch',
    unit: 'ms',
    less: 'faster'
  },
  readyMs: {
    key: 'readyMs',
    label: 'Ready',
    hint: 'until the CPU goes quiet',
    unit: 'ms',
    less: 'faster'
  },
  memoryMB: {
    key: 'memoryMB',
    label: 'Memory',
    hint: 'all processes, after launch',
    unit: 'MB',
    less: 'less'
  },
  processes: {
    key: 'processes',
    label: 'Processes',
    hint: 'per running app',
    unit: 'count',
    less: 'fewer'
  },
  threads: {
    key: 'threads',
    label: 'Threads',
    hint: 'across all processes',
    unit: 'count',
    less: 'fewer'
  },
  idleCpuPercent: {
    key: 'idleCpuPercent',
    label: 'CPU at rest',
    hint: 'of one core, 10 s after ready',
    unit: 'percent',
    less: 'less'
  }
}

export default METRICS
