import {useMemo} from 'react'
import {View} from 'react-native'
import {msg} from '@lingui/core/macro'
import {useLingui} from '@lingui/react'
import {Trans} from '@lingui/react/macro'

import {useCleanError} from '#/lib/hooks/useCleanError'
import {useRequireAuth} from '#/state/session'
import {OUTER_SPACE} from '#/screens/PostThread/const'
import {atoms as a, useTheme} from '#/alf'
import {Button, ButtonIcon, ButtonText} from '#/components/Button'
import {ArrowRotateCounterClockwise_Stroke2_Corner0_Rounded as RetryIcon} from '#/components/icons/ArrowRotate'
import * as Layout from '#/components/Layout'
import {Text} from '#/components/Typography'

export function ThreadError({
  error,
  onRetry,
}: {
  error: Error
  onRetry: () => void
}) {
  const t = useTheme()
  const {_} = useLingui()
  const cleanError = useCleanError()
  const requireSignIn = useRequireAuth()

  const needsSignIn = useMemo(() => {
    const message = error.message.toLowerCase()
    return (
      message.includes('login required') || message.includes('unauthorized')
    )
  }, [error])

  const {title, message} = useMemo(() => {
    let title = _(msg`Error loading post`)
    let message = _(msg`Something went wrong. Please try again in a moment.`)

    const {raw, clean} = cleanError(error)

    if (needsSignIn) {
      title = _(msg`Sign in to view this post`)
      message = _(
        msg`External campus content is only available to signed-in members.`,
      )
    } else if (error.message.startsWith('Post not found')) {
      title = _(msg`Post not found`)
      message = clean || raw || message
    }

    return {title, message}
  }, [_, error, cleanError, needsSignIn])

  const onSignIn = () => requireSignIn(() => {})

  return (
    <Layout.Center>
      <View
        style={[
          a.w_full,
          a.align_center,
          {
            padding: OUTER_SPACE,
            paddingTop: OUTER_SPACE * 2,
          },
        ]}>
        <View
          style={[
            a.w_full,
            a.align_center,
            a.gap_xl,
            {
              maxWidth: 260,
            },
          ]}>
          <View style={[a.gap_xs]}>
            <Text
              style={[
                a.text_center,
                a.text_lg,
                a.font_semi_bold,
                a.leading_snug,
              ]}>
              {title}
            </Text>
            <Text
              style={[
                a.text_center,
                a.text_sm,
                a.leading_snug,
                t.atoms.text_contrast_medium,
              ]}>
              {message}
            </Text>
          </View>
          {needsSignIn ? (
            <Button
              label={_(msg`Sign in`)}
              size="small"
              variant="solid"
              color="primary"
              onPress={onSignIn}>
              <ButtonText>
                <Trans>Sign in</Trans>
              </ButtonText>
            </Button>
          ) : (
            <Button
              label={_(msg`Retry`)}
              size="small"
              variant="solid"
              color="secondary_inverted"
              onPress={onRetry}>
              <ButtonText>
                <Trans>Retry</Trans>
              </ButtonText>
              <ButtonIcon icon={RetryIcon} position="right" />
            </Button>
          )}
        </View>
      </View>
    </Layout.Center>
  )
}
