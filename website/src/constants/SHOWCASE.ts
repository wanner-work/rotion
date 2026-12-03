import type ShowcaseHotspot from '@/interfaces/ShowcaseHotspot'

// The hero screenshot made clickable: one real render per view (written by
// scripts/website-screens) and the spots on the tabs, the sidebar and the
// toggle that switch between them. Boxes are in percent of the screenshot, so
// they move with it; re-measure them when the window chrome moves.
const SHOWCASE: {
  screens: Record<string, string>
  hotspots: ShowcaseHotspot[]
} = {
  screens: {
    launch: './screens/showcase.webp',
    'launch-closed': './screens/showcase-toggle.webp',
    tasks: './screens/showcase-db.webp',
    weekly: './screens/showcase-weekly.webp',
    roadmap: './screens/showcase-roadmap.webp'
  },
  hotspots: [
    {
      label: 'Tab: Atlas 2.0 launch plan',
      target: 'launch',
      box: [17.5, 0.64, 13.85, 3.36]
    },
    {
      label: 'Tab: Launch tasks',
      target: 'tasks',
      box: [31.85, 0.64, 13.85, 3.36]
    },
    {
      label: 'Tab: Weekly sync',
      target: 'weekly',
      box: [46.15, 0.64, 13.85, 3.36]
    },
    {
      label: 'Tab: Roadmap 2027',
      target: 'roadmap',
      box: [60.45, 0.64, 13.85, 3.36]
    },
    {
      label: 'Sidebar: Atlas 2.0 launch plan',
      target: 'launch',
      box: [0.85, 12, 15.8, 3.04]
    },
    {
      label: 'Sidebar: Weekly sync',
      target: 'weekly',
      box: [0.85, 15.12, 15.8, 3.04]
    },
    {
      label: 'Sidebar: Roadmap 2027',
      target: 'roadmap',
      box: [0.85, 25.52, 15.8, 3.04]
    },
    {
      label: 'Sidebar: Launch tasks',
      target: 'tasks',
      box: [0.85, 54.64, 15.8, 3.04]
    },
    {
      label: 'Toggle: Do we keep the legacy export format?',
      target: 'toggle',
      box: [33.8, 79.84, 21.7, 3.04]
    }
  ]
}

export default SHOWCASE
