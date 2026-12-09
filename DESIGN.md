# Open Campus Frontend Design & Interaction Specification

This document defines the unified UI style and interaction contract for custom and customized modules in `open-campus/social-app` (Web / PWA and Android APK). It complements [AGENTS.md](./social-app/AGENTS.md) and [decisions-frontend-unification.md](./docs/decisions-frontend-unification.md).

## 1. Page Shell & Layout

- **Secondary screens**: Always use `<Layout.Screen>` + `<Layout.Header.Outer>` (`BackButton`, `Content` / `TitleText`, `Slot`) + `<Layout.Content>`. Never use legacy `ViewHeader` or wrap pages in an outer manual `ScrollView`.
- **Flat settings grammar**: Use `<SettingsList.Container>`, `<SettingsList.Group>`, `<SettingsList.Item>`, `<SettingsList.LinkItem>`, `<SettingsList.PressableItem>`, and `<SettingsList.Divider>`.
  - Group related items with spacing and dividers; do not nest bordered gray cards (`bg_contrast_25` + `border_contrast_low`) inside `SettingsList.Item`.
  - Reserve single-layer subtle containers (`t.atoms.bg_contrast_25` + `t.atoms.border_contrast_low`, `a.rounded_md`) strictly for focal one-time secrets or verification tokens (e.g., newly generated invite code, migration challenge code).

## 2. Visual Tokens & De-Slop Rules

- **ALF tokens only**: Use static atoms (`atoms as a`) and `useTheme()` (`t.atoms.*`, `t.palette.*`). Avoid hardcoded magic pixel numbers when an ALF token fits (`2xs`..`4xl` spacing, `a.text_xs`..`a.text_4xl` typography).
- **Typography**: Keep at most 4 font sizes per screen with a minimum size of 12px (`a.text_xs`); create hierarchy using weight, contrast (`text` vs `text_contrast_medium`), and spacing.
- **Radii**: Inner nested element radius must stay smaller than outer container radius minus padding.
- **No decorative AI slop**: Do not add decorative gradients, glows, neon borders, left-edge color bars without status meaning, eyebrow pill tags repeating the heading, or emoji inside UI controls/buttons (use `#/components/icons/*`).
- **Buttons**: Always use the `color` prop (`'primary' | 'secondary' | 'secondary_inverted' | 'negative' | 'primary_subtle' | 'negative_subtle'`) and `size` / `shape`. Never pass deprecated `variant="solid" | "outline" | "ghost"`.

## 3. Logged-Out & Entry Architecture

- **Shared Open Campus shell**: Desktop web uses a two-column split (content column + `SPLASH_ART_SVG` visual panel). Mobile web, Android native splash, and invite landing share one single-column Open Campus shell (`Logo` + `Open Campus`, never Bluesky `Logotype` or Bluesky copy).
- **CTA hierarchy**:
  - Primary CTA: **Sign in** (`color="primary"`, `size="large"`).
  - Secondary CTA: **Create account with invite** (`color="secondary"`, `size="large"`).
  - Public utility links in footer: direct link to **Claim or remove synced content** (`/settings/legacy-accounts`), Support, Privacy, Terms, and language selector.
- **Logged-in settings & drawer**: Keep `Invite codes`, `Linked accounts`, and `Content filters` as unique top-level entries in Settings (do not duplicate `Linked accounts` under Account Settings). Point the drawer's invite action to `/settings/invite-codes` and hide disabled upstream entries (`Beta features`, contact import) when `OPEN_CAMPUS_CLOSED` is enabled.

## 4. Interaction & Feedback Contract

- **Confirmation prompts (`Prompt.Basic`)**:
  - Required for irreversible, quota-consuming, destructive, or draft-discarding actions: revoking an invite code, switching a legacy binding to `opt_out` or verifying content takedown, ending a poll early, and removing a draft poll that already has option text or images.
  - Ordinary single-tap interactions (such as voting on a poll option) remain immediate without a confirmation modal.
- **Optimistic toggles vs explicit actions**:
  - Immediate preference toggles (hiding unfollowed synced posts, toggling preset muted words, switching legacy binding sync/pause or heritage badge visibility) update optimistically and remain silent on success; only roll back and show an error `Toast` on failure.
  - Explicit creation/mutation/copy actions (generating an invite code, copying codes/links, completing claim/takedown, quick-hiding a source from a post menu) show a clear result `Toast` (with an undo action when reversible).
- **Errors & retries**: Every async failure state (page load, dialog request, or short-link resolution) must render `<Admonition type="error">` with an explicit **Retry** (and **Back** where applicable) button. Never use legacy `ErrorMessage` or fail silently.
- **Dialogs & haptics**: Every custom `<Dialog.Outer>` includes `<Dialog.Handle />` (native) and `<Dialog.Close />` (web). Run navigation, state updates, or follow-up modals inside `control.close(() => ...)`. Pair key taps, confirmations, and errors with `useHaptics()`.

## 5. Internationalization & Code Hygiene

- **Lingui (`sourceLocale: 'en'`)**: All user-facing copy in source files must be written in English using modern `@lingui/react/macro` (`<Trans>`, `const {t: l, i18n} = useLingui()`). Never write bare Chinese strings, Chinese source strings in macros, or legacy `_(msg\`...\`)`.
- **Dates & numbers**: Format timestamps via `i18n.date` or `#/lib/strings/time` (`formatDateTime`).
- **Modularization**: Place domain code in `src/features/<domain>/` with thin screen wrappers in `src/screens/`. Keep every non-test file under 400 lines (hard check ceiling: 450 lines / 20 KB).
- **Network & auth**: All custom XRPC endpoints must go through `campusXrpcFetch` (`#/lib/campus-xrpc`) and TanStack Query (`createQueryKey`) so authenticated calls benefit from automatic token refresh and 401 handling.
- **React Compiler**: Do not add manual `useMemo` or `useCallback` unless required by a hook dependency or non-React referential stability constraint.
