# Share card

Client-side Bilibili-style post share card for the independent image sharing
MVP.

## Open it

When `SHARE_CARD_ENABLED` is true, each public post overflow menu has a
`生成分享图` item:

- full post controls menu (`PostMenuItems`), or
- compact menu rows that use `PostMenuControlItems`.

The item opens `ShareCardDialog` with a preview and platform actions.

## Card

- Fixed 600 logical px width, dynamic height capped at
  `SHARE_CARD_MAX_HEIGHT` (1800 logical px, 3600 physical px at the 2x capture
  scale). The transparent outer mat, window border, content padding, and action
  bar all count toward the cap.
- The exported PNG has a transparent background: only a 10px-radius floating
  window, its 1px border, and the soft shadow are drawn. The shadow is many
  very low-alpha layers so it fades to fully transparent before the image edge,
  which makes the pasted image look like a window hovering over the chat.
  `react-native-view-shot`'s web capture is patched to pass
  `backgroundColor: null` to html2canvas so the alpha channel survives export.
- There is no title bar. The window starts directly with the author identity,
  keeping the composition calm and leaving more height for the post.
- The card follows the app's active color mode automatically via
  `useThemeName`: light uses white/#F6F5F4 surfaces, while dark/dim use
  #242424/#303030 surfaces with a 1px light window edge and a subtle
  `rgba(255,255,255,0.08)` outline around the text surface. The embedded media
  is wrapped in `ThemeProvider` with the active theme. The product mark keeps
  the same brand blue in both modes. The QR has no background of its own: dark
  modules sit directly on the light action bar, and inverted light modules sit
  directly on the dark action bar.
- The author identity (avatar, display name, and handle) sits at the top of the
  window body. Post text always renders in a subtle Adwaita surface, including
  when images or other media follow it; the embed sits below that surface.
- The card shows the author identity, the post body (text plus its embed), and
  the QR action bar. The source badge, date, and engagement stats are
  intentionally omitted.
- When the body exceeds the space left by the QR footer, the overflow is clipped
  above the footer and a gradient fades the last visible content into the card
  background. The QR footer itself is never clipped, so the conversion target
  stays visible.
- Body text is not line-clamped; the overall height cap, not a fixed line count,
  decides where the body ends.
- Body text uses the same `RichText` component and the same
  `[a.flex_1, a.text_md]` style as the website, with the post's record facets,
  mentions, links, hashtags, emoji, and line breaks preserved instead of a plain
  collapsed string. Font size, line height, and theme text/link colors come from
  the shared control rather than being overridden by the card. The body is
  wrapped in `pointerEvents="none"` so links cannot be activated in the capture
  preview.
- The post body reuses the shared feed embed renderer
  (`src/components/Post/Embed`) rather than maintaining a second set of image,
  poll, link, and quote renderers.
- The embed is wrapped in `ThemeProvider` with the active app theme, so it
  matches the light or dark card.
- Single images use their own aspect ratio up to the thread view's 1:4 tall
  bound; images taller than that are still cropped. Multiple images use the
  feed's static grid instead of the swipeable carousel, so a captured card
  shows them together.
- The static grid keeps the feed's cell shapes: 2-3 images use square cells and
  4 images use the feed's 1.5 ratio cells, so those images are cropped to fill
  the grid rather than shown at their own aspect ratio.
- The grid supports up to four images. A gallery with more than four images
  shows only the first four on the card.
- Video embeds render only the local poster thumbnail plus a play badge. The
  native/web video surface is not mounted, because view-shot and html2canvas
  can capture it as a black frame.
- Links, quotes, records, and polls render through the same feed embed path and
  inherit its layout and moderation treatment.
- Embeds with an unknown type show a small unsupported placeholder.
- Images are resolved through `resolveLocalAssetUrl`, so the card uses local
  blobs instead of arbitrary remote hosts.
- The 64px bottom action bar places the `#3584E4` product mark immediately to
  the left of the large bold `加入对话` label, then a right-aligned two-line
  link block before the 48px QR code. The first link line is `domain/s/`; the
  second line is the larger bold card id. The link is the same value encoded in
  the QR, strips the `http(s)://` prefix, and uses the normal ink color (white
  in dark mode). `加入对话` is a Lingui macro so it is extracted and translated
  like the rest of the app. At the 2x capture scale the code is 96 physical px,
  still scannable while leaving most of the height cap for post content.
- The QR keeps slightly rounded modules and eyes but uses solid theme ink on a
  transparent background, not a gradient or a tile: `#241F31` in light mode,
  white in dark mode.
- New cards use eight unprefixed base62 characters and the QR/copy actions use
  `/s/{cardId}` instead of the full profile path. Legacy `sc_...` card ids still
  resolve, but new cards no longer use the prefix. The `/s/:cardId` app route
  calls the public `app.openncut.share.resolveCard` endpoint, then replaces the
  URL with the canonical `/profile/{handle}/post/{rkey}?share={cardId}` path on
  web (or replaces the current native screen with `PostThread`). This reduces
  the encoded URL from roughly 90–120 characters to about 33–36, so the QR drops
  from ~41×41 to ~29×29 modules.
- The dialog calls `app.openncut.share.createCard` on open and passes the
  returned `shortPath` (falling back to `sharePath`) to the card. `ShareCard`
  falls back to the demo URL only when `shareUrl` is undefined, for tests and
  Storybook.
- No view counts are shown or fabricated.

## Saving and sharing

- The dialog calls `createShareCard` once per open, showing a QR loader while
  the card is created and an inline retry if it fails. Logged-out callers are
  sent to sign-in from the menu and still see a login-required state if the
  dialog is reached without a session.
- Native: `view-shot` captures a 2x PNG to a temp file. Save requests write-only
  photo permission and uses `expo-media-library`; Share opens `expo-sharing`.
- Web: `view-shot` captures to a data URI and the dialog downloads it as a PNG.
  Web capture relies on html2canvas and can fail for cross-origin images or
  unsupported SVG paint. On failure the dialog copies the public post link and
  shows a warning toast.

Avatar, top-level image/gallery media, and video-poster URLs are prefetched when
the dialog opens. Because the embed renderer owns its own media loading, the card
reports media readiness when that prefetch settles, with an 8 second fallback so
a failed request cannot disable the actions forever. Link-card thumbnails and
image media nested inside quote/poll embeds are not part of this readiness
signal. Posts with no avatar or tracked embed media report ready immediately.
The action buttons stay disabled until the card reports ready.

## Attribution

- A post thread opened with `?share={cardId}` accepts both new eight-character
  ids and legacy `sc_...` ids, then stores the card ID locally for 30 days on
  native (MMKV) or web (`localStorage`).
- The landing page makes best-effort, once-per-UTC-day client calls to
  `trackScan` and `trackView`; the server also dedupes by card/post, day, and
  salted IP hash. Tracking failures are ignored.
- Signup reads the stored card ID, sends it as `shareCardId`, and clears it only
  after account creation succeeds. Failed signups keep it for a retry.

## Rollout

- Web is on by default. Set `EXPO_PUBLIC_SHARE_CARD=false` to disable it.
- Android/native is off by default. Enable it with
  `EXPO_PUBLIC_SHARE_CARD=true`.
- Review the 2-4 week pilot with
  `GET /admin/share/stats?days=28`.
- Success thresholds: detail-to-generate >= 5%, generate-to-scan >= 10%, and
  scan-to-signup >= 5%.
- The stats rates are ratios: compare `cardPerView`, `scanPerCard`, and
  `signupPerScan` against `0.05`, `0.10`, and `0.05` respectively.
- If a threshold is below target, iterate the card design/content before
  enabling native.
- There is no author opt-out or in-card complaint entry; the existing Notice &
  Takedown process is the backstop.

## Daily cap

- The server enforces a per-viewer daily `createCard` cap.
  `OPEN_CAMPUS_SHARE_DAILY_LIMIT` defaults to 20 and clamps to `0..=1000`;
  `0` disables the cap.
- The limiter is process-local: it resets on restart and assumes the closed
  deployment's single server instance. It is a guardrail, not a cross-instance
  quota.
