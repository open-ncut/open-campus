# Open Campus closed mode

Open Campus builds the Bluesky client with a closed media and network policy.
This file documents the client-side invariants; deployment-level egress
isolation lives in `../../deploy/closed/README.md` (repository root).

## Enablement

`OPEN_CAMPUS_CLOSED` is exported from `src/env/common.ts` and defaults to
`true`. `EXPO_PUBLIC_OPEN_CAMPUS_CLOSED=false` (or `0`) is the only way to
disable it, intended for local experiments. Do not ship a build with it
disabled.

## Media guard

`src/lib/media/localAsset.ts` is the single URL policy:

- accepted: `cid:<cid>`, a bare CID, same-origin `/blobs/<cid>`, the configured
  service's `/blobs/<cid>` URL, and local previews (`file:`, `blob:`,
  `data:image/*`, `data:video/*`).
- rejected: every external `http(s)` URL, protocol-relative URL, invalid CID,
  non-Blob same-origin path, and non-image/video `data:` URL.

Automatic media entry points call the guard before handing a URI to
`expo-image`, `<video>`, CSS backgrounds, or a WebView:

- post images (`ImageEmbed`, `AutoSizedImage`, `MediaPreview`)
- avatars and banners (`UserAvatar`, `UserBanner`)
- video poster and playback URLs (`VideoEmbed` web and native)
- link cards (`ExternalEmbed`, `AtCard`, `StandardSiteEmbed`, profile links)
- starter-pack share cards and Atmosphere cards

A rejected URI renders a placeholder; it never falls back to the upstream URL.

## Network policy

Closed mode removes automatic third-party requests. The following are disabled
or routed locally:

| Feature | Closed behavior |
| --- | --- |
| cardyb link metadata / favicon | no fetch; cards use record text only |
| GIF search | picker hidden, queries disabled, provider URLs return empty |
| video upload/playback | multipart upload goes to the local service when its FFmpeg worker is available; playback uses a local MP4 Blob |
| external players/iframes | `parseEmbedPlayerFromUrl` returns undefined; no WebView |
| embed.bsky.app snippet | share embed dialog hidden; no script generated |
| go.bsky.app short links / safelink | no automatic resolution/check |
| GrowthBook | init/refresh no-op |
| metrics / Sentry / Bitdrift | disabled |
| geolocation / Live Events / App Config | no fetch; defaults used |
| chat service | `CHAT_SERVICE` points at the local service |
| native push | opt-in via `EXPO_PUBLIC_OPEN_CAMPUS_PUSH=true`; device registration points at the local service |

Ordinary external links are still clickable and open in the browser after the
user acts.

## CSP

`public/index.html` contains the production CSP. The theme bootstrap is a
separate same-origin file (`public/theme-init.js`), so `script-src` stays
`'self'`. React Native Web requires `style-src 'unsafe-inline'`; scripts do not.

The loopback entries in `connect-src`, `img-src`, and `media-src` exist only
so `expo start --web` (8081) can reach the local Rust server (3000) for XRPC
and local Blob images. `connect-src` also allows `blob:` and `data:` because
the web composer reads its own local image previews with `fetch()` while
compressing and uploading them; it does not authorize any external host.
Production deployments
behind the edge use the same-origin header in `deploy/closed/nginx.conf`,
which excludes loopback and also adds `frame-ancestors 'none'` (not supported
by meta CSP); both policies apply in the browser, so the stricter header wins.

## Tests and checks

```bash
cd open-campus/social-app
pnpm test src/lib/media/__tests__/localAsset.test.ts
pnpm test src/components/images/__tests__/AutoSizedImage.test.tsx

cd open-campus
./scripts/check-closed-web.sh
```

The static check fails on production references to `cdn.bsky.app`,
`cardyb.bsky.app`, `gifs.bsky.app`, `video.bsky.app`,
`ogcard.cdn.bsky.app`, `/proxy/image`, inline entry scripts, missing CSP
directives, or wildcard `connect-src`/`img-src`. Tests and fixtures are exempt
because they intentionally contain external URLs.

Jest sets `EXPO_PUBLIC_OPEN_CAMPUS_CLOSED=false` in `jest/jestSetup.js` so
upstream suites can keep covering the full Bluesky feature set. Closed-policy
tests mock `#/env` or exercise `localAsset` directly.
