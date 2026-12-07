# Harness logos (`HarnessLogos.xcassets`)

Each harness's own mark, shown beside its answers, in the composer, and in
routine and session lists in the sidebar, routine history and menu bar panel. The
marks are the owners' trademarks; they identify the service they belong to.

Sidebar and menu panel rows use `HarnessStatusIcon` as their primary marker:
a 20 pt monochrome mark in a 24 pt slot, with the existing status dot or
session spinner in its bottom trailing corner. A 1.5 pt background halo
separates the badge from the mark. Captions keep the harness name without
repeating the logo. Routine history uses `HarnessMetadata`, a 12 pt monochrome
mark with a 4 pt gap beside its metadata. All dimensions scale with interface
zoom. Names stay accessible; decorative marks are hidden from VoiceOver and
status badges keep their spoken state. Routine marks follow current settings;
session marks use the run's harness snapshot. Chat and composer marks retain
their 14 pt size.
Metadata marks use the primary text color, including the native selection
color. The chat keeps Claude's orange; small list marks stay monochrome for
contrast on gray sidebar and panel backgrounds. While the sidebar holds focus
in the active window, selected text uses a contrasting black or white foreground
from `SidebarText`; selected monochrome harness marks use that foreground too.
When focus leaves the list, titles and marks return to the primary text color
and captions to the secondary color on the gray selection.

`RunActivityIndicator` rotates an asymmetric 8 pt arc once every 1.2 seconds
as a Core Animation `SpinnerArc`, matching the composer's stop ring. The open arc makes
motion visible at badge size; Reduce Motion leaves it still. Its light/dark foreground stays legible
on the badge halo even when the row is selected; the native mini progress
view became white on its light halo in a selected row.

- `harness-claude`: the Claude mark, from Simple Icons (`claude`, CC0 SVG data), as super.engineering shows Claude Code sessions.
- `harness-codex`: the monochrome cloud and terminal mark from the official
  Codex desktop app's inline `codex-icon` SVG in the `.vite/build/main-*.js`
  entry of `Contents/Resources/app.asar`.
  The path data and 20-unit viewport are unchanged; `currentColor` becomes black
  for asset-catalog compilation, and the view applies the template color.
- `harness-grok`: the Grok mark, cut from the two glyph paths of
  `https://grok.com/images/favicon.svg` (the app-icon background left out).
  Its viewport includes the complete 56...456-unit path bounds, with a 4-unit
  margin on each side so the extended rays remain visible.
- `harness-antigravity`: the official one-color icon from
  [Google Antigravity's press assets](https://antigravity.google/press),
  [`antigravity-icon__one-color.svg`](https://antigravity.google/assets/image/brand/antigravity-icon__one-color.svg),
  with its path and viewport unchanged.
- `harness-pi`: the pi logo's 4x4 pixel grid from the installed package's
  `dist/modes/interactive/components/pi-logo.js` (`piLogoLines`), drawn as one
  monochrome path with a 0.4-unit margin around the 4-unit grid, so the solid
  blocks match the other logos' optical size; the coral, blue and yellow brand
  colors are dropped for the template rendering.

Shell uses the system `apple.terminal` symbol.
