export default interface ShowcaseHotspot {
  label: string
  // The screen this spot shows, or 'toggle' to open and close the toggle on
  // the launch plan.
  target: string
  // Left, top, width, height in percent of the 1440 × 900 screenshot.
  box: [number, number, number, number]
}
