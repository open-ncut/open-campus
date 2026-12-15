import {useEffect, useState} from 'react'
import {Pressable, ScrollView, View} from 'react-native'
import {SvgXml} from 'react-native-svg'
import {Trans, useLingui} from '@lingui/react/macro'

import {useLoggedOutViewControls} from '#/state/shell/logged-out'
import {
  atoms as a,
  useBreakpoints,
  useLayoutBreakpoints,
  useTheme,
  web,
} from '#/alf'
import {AppLanguageDropdown} from '#/components/AppLanguageDropdown'
import {CampusBrandLockup} from '#/components/auth/CampusBrandLockup'
import {TimesLarge_Stroke2_Corner0_Rounded as TimesIcon} from '#/components/icons/Times'
import * as Layout from '#/components/Layout'
import {InlineLinkText} from '#/components/Link'
import {IS_WEB, OPEN_CAMPUS_CLOSED} from '#/env'

/**
 * Shared logged-out and invite-landing shell. Desktop web renders a two-column
 * split with static artwork, while mobile web, native, and invite landing share
 * one single-column layout.
 */
export function CampusAuthShell({
  children,
  onDismiss,
  testID = 'noSessionView',
  showBrandHeader = true,
}: {
  children: React.ReactNode
  onDismiss?: () => void
  testID?: string
  showBrandHeader?: boolean
}) {
  const {t: l} = useLingui()
  const t = useTheme()
  const {gtPhone} = useBreakpoints()
  const {rightNavVisible} = useLayoutBreakpoints()
  const isDesktop = IS_WEB && rightNavVisible

  const body = (
    <View style={[a.flex_1, {minWidth: 0}]}>
      <ScrollView
        style={[a.flex_1]}
        contentContainerStyle={[
          a.flex_grow,
          a.justify_center,
          isDesktop
            ? [a.px_4xl, a.py_3xl]
            : gtPhone
              ? [a.px_3xl, a.py_2xl]
              : [a.px_xl, a.py_2xl],
        ]}
        keyboardShouldPersistTaps="handled">
        <View style={[a.w_full, a.mx_auto, a.gap_xl, {maxWidth: 440}]}>
          {showBrandHeader && (
            <CampusBrandLockup
              allowVariants
              logoWidth={isDesktop ? 44 : 38}
              logoFill={t.palette.primary_500}
              logotypeWidth={116}
              textStyle={[a.text_xl]}
              style={[a.gap_md]}
            />
          )}
          {children}
        </View>
      </ScrollView>
      <AuthFooter isDesktop={isDesktop} onDismiss={onDismiss} />
    </View>
  )

  return (
    <>
      {onDismiss && (
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={l`Close`}
          accessibilityHint={l`Closes sign-in view`}
          style={[
            a.absolute,
            a.p_lg,
            a.z_50,
            {
              top: 12,
              right: 12,
            },
          ]}
          onPress={onDismiss}>
          <TimesIcon width={24} style={t.atoms.text} />
        </Pressable>
      )}

      {isDesktop ? (
        <View
          testID={testID}
          style={[
            a.flex_1,
            a.w_full,
            a.flex_row,
            t.atoms.bg,
            web({minHeight: '100dvh'}),
          ]}>
          {body}
          <VisualPanel />
        </View>
      ) : IS_WEB ? (
        <Layout.Center
          style={[a.flex_1, a.w_full, t.atoms.bg, web({minHeight: '100dvh'})]}
          ignoreTabletLayoutOffset>
          <View testID={testID} style={[a.flex_1, a.w_full]}>
            {body}
          </View>
        </Layout.Center>
      ) : (
        <View testID={testID} style={[a.flex_1, a.w_full, t.atoms.bg]}>
          {body}
        </View>
      )}
    </>
  )
}

function VisualPanel() {
  const t = useTheme()
  const [rawSvg, setRawSvg] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    void import('#/view/com/auth/splashArt').then(mod => {
      if (!cancelled) {
        setRawSvg(mod.SPLASH_ART_SVG)
      }
    })
    return () => {
      cancelled = true
    }
  }, [])

  const art = rawSvg
    ? rawSvg
        .replaceAll('#000000', t.palette.contrast_900)
        .replaceAll('#FF5678', t.palette.primary_500)
    : null

  return (
    <View
      testID="splashVisualPanel"
      accessible={false}
      aria-hidden
      importantForAccessibility="no-hide-descendants"
      style={[
        a.flex_1,
        a.align_center,
        a.justify_center,
        a.border_l,
        a.p_4xl,
        t.atoms.bg_contrast_25,
        t.atoms.border_contrast_low,
        {minWidth: 0},
      ]}>
      <View
        style={[
          a.w_full,
          a.align_center,
          a.justify_center,
          {maxWidth: 520, aspectRatio: 1024 / 768},
        ]}>
        {art ? <SvgXml xml={art} width="100%" height="100%" /> : null}
      </View>
    </View>
  )
}

function AuthFooter({
  isDesktop,
  onDismiss,
}: {
  isDesktop: boolean
  onDismiss?: () => void
}) {
  const t = useTheme()
  const {t: l} = useLingui()
  const controls = useLoggedOutViewControls()
  const linkStyle = [a.text_sm, t.atoms.text_contrast_medium]

  const onPressPublicLink = () => {
    controls?.setShowLoggedOut?.(false)
    onDismiss?.()
  }

  return (
    <View
      style={[
        isDesktop ? a.px_4xl : a.px_xl,
        a.py_lg,
        a.border_t,
        a.flex_row,
        a.align_center,
        a.flex_wrap,
        a.gap_md,
        t.atoms.border_contrast_low,
      ]}>
      {OPEN_CAMPUS_CLOSED ? (
        <>
          <InlineLinkText
            style={linkStyle}
            label={l`Claim or remove synced content`}
            to="/settings/legacy-accounts"
            onPress={onPressPublicLink}>
            <Trans>Claim or remove synced content</Trans>
          </InlineLinkText>
          <InlineLinkText
            style={linkStyle}
            label={l`Open Campus support`}
            to="/support"
            onPress={onPressPublicLink}>
            <Trans>Support</Trans>
          </InlineLinkText>
          <InlineLinkText
            style={linkStyle}
            label={l`Open Campus privacy policy`}
            to="/support/privacy"
            onPress={onPressPublicLink}>
            <Trans>Privacy</Trans>
          </InlineLinkText>
          <InlineLinkText
            style={linkStyle}
            label={l`Open Campus terms of service`}
            to="/support/tos"
            onPress={onPressPublicLink}>
            <Trans>Terms</Trans>
          </InlineLinkText>
        </>
      ) : (
        <>
          <InlineLinkText
            style={linkStyle}
            label={l`Learn more about Bluesky`}
            to="https://bsky.social">
            <Trans>Business</Trans>
          </InlineLinkText>
          <InlineLinkText
            style={linkStyle}
            label={l`Read the Bluesky blog`}
            to="https://bsky.social/about/blog">
            <Trans>Blog</Trans>
          </InlineLinkText>
          <InlineLinkText
            style={linkStyle}
            label={l`See jobs at Bluesky`}
            to="https://bsky.social/about/join">
            <Trans comment="Link to a page with job openings at Bluesky">
              Jobs
            </Trans>
          </InlineLinkText>
        </>
      )}

      <View style={[a.flex_1]} />

      {IS_WEB && <AppLanguageDropdown />}
    </View>
  )
}
