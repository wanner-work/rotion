import data from '@/data/benchmark.json'
import type Benchmark from '@/interfaces/Benchmark'

export default function getBenchmark(): Benchmark {
  return data as Benchmark
}
