# Neutral landing illustrations

Generated from [Open Doodles](https://www.opendoodles.com/) (CC0) for Open
Campus. These replace the commissioned Bluesky artwork for themable builds; the
original files stay in `assets/illustrations/` for reference and are not
modified.

`reading.svg` is the source embedded in `src/view/com/auth/splashArt.ts` and
rendered by `CampusAuthShell` (`src/components/auth/CampusAuthShell.tsx`).
`CampusAuthShell` replaces the `#000000` line art and `#FF5678` accent at
runtime so the illustration, logo, and wordmark follow the active theme accent
without maintaining separate raster files per preset.
