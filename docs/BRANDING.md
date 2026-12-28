# Switchboard AI brand assets

![Graphite app icon and the Switchboard AI wordmark on dark and light backgrounds](images/graphite.webp)

The Graphite app icon has four silver and slate tiles on a charcoal background. The two brighter tiles run from top left to bottom right. Keep the tiles upright and preserve the space around the icon.

## Choose an asset

| Surface | Artwork |
| --- | --- |
| App, installer or product page | [Original SVG](../src-tauri/icons/switchboard.svg) · [512 px PNG](../src-tauri/icons/icon.png) · [macOS ICNS](../src-tauri/icons/icon.icns) · [Windows ICO](../src-tauri/icons/icon.ico) |
| Light background | [Wordmark](../src/assets/switchboard/wordmark-light.svg) · [Small mark](../src/assets/switchboard/mark-light.svg) |
| Dark background | [Wordmark](../src/assets/switchboard/wordmark-dark.svg) · [Small mark](../src/assets/switchboard/mark-dark.svg) |
| macOS menu bar | [Monochrome template](../src/assets/switchboard/template.svg) · [18 px PNG](../src-tauri/icons/tray.png) |

Use the wordmark when the name and symbol need to travel together. For a toolbar with a text heading, use the 16 px mark alongside the live heading. The menu bar uses the template’s alpha channel so macOS can adjust the color.

## Colors

| Use | Primary | Secondary |
| --- | --- | --- |
| App icon tiles | Silver `#F7F9FF` | Slate `#929AAA` |
| Light backgrounds | `#23252A` | `#89909C` |
| Dark backgrounds | `#FBFBFE` | `#92969F` |

The icon background runs from `#50525B` through `#28292F` to `#111215`. Profile colors and [vendor artwork](../src/assets/README.md) are independent of this palette.

## Regenerate the files

From the repository root with dependencies installed, run the first command after editing the app icon SVG. The second rebuilds the small marks, wordmarks and menu bar template from the geometry and colors in the script.

```sh
npm run tauri -- icon src-tauri/icons/switchboard.svg
node scripts/generate-switchboard-marks.cjs
```

Check the toolbar on both light and dark backgrounds and inspect the app icon at 16, 32 and 128 px. The README uses the 256 px version for high-density displays.
