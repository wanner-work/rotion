import { defineConfigWithRules } from '@wanner.work/oxlint-rules'

export default defineConfigWithRules({
  categories: {
    correctness: 'error'
  },
  // Generated primitives from shadcn/ui, beUI and Rare UI: several exports per
  // file by design, so the one-component-per-file rules do not apply.
  ignorePatterns: ['src/components/ui/**']
})
