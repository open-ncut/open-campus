import {View} from 'react-native'
import {Trans, useLingui} from '@lingui/react/macro'

import {toNiceDomain} from '#/lib/strings/url-helpers'
import {atoms as a, useTheme} from '#/alf'
import {CircleInfo_Stroke2_Corner0_Rounded as CircleInfoIcon} from '#/components/icons/CircleInfo'
import {Warning_Stroke2_Corner0_Rounded as WarningIcon} from '#/components/icons/Warning'
import {Text} from '#/components/Typography'
import * as Item from '../Item'
import {type NotificationOf} from '../types'

/**
 * A first-class system notice or warning sent by the service. Renders with an
 * info or warning icon, title, body, and timestamp. When `url` is present, the
 * row opens it via `Item.Root`; otherwise the row is static and does not
 * navigate anywhere.
 */
export function SystemNoticeNotification({
  notification,
}: {
  notification: NotificationOf<'systemNotice'>
}) {
  const t = useTheme()
  const {t: l} = useLingui()
  const backgroundColor = Item.useRowBackgroundColor(notification.isRead)
  const {title, body, level, url} = notification
  const isWarning = level === 'warning'
  const domain = url ? toNiceDomain(url) : undefined

  const accessibilityLabel = isWarning
    ? l`Warning: ${title}. ${body}`
    : l`System notice: ${title}. ${body}`

  const content = (
    <>
      <View
        style={[
          a.rounded_full,
          a.align_center,
          a.justify_center,
          a.flex_shrink_0,
          {
            width: Item.AVATAR_SIZE,
            height: Item.AVATAR_SIZE,
            backgroundColor: isWarning
              ? t.palette.negative_50
              : t.palette.primary_50,
          },
        ]}>
        {isWarning ? (
          <WarningIcon
            size="lg"
            fill={t.palette.negative_500}
            testID="system-notice-icon-warning"
          />
        ) : (
          <CircleInfoIcon
            size="lg"
            fill={t.palette.primary_500}
            testID="system-notice-icon-info"
          />
        )}
      </View>
      <Item.Content>
        <Item.PrimaryText style={a.font_semi_bold}>{title}</Item.PrimaryText>
        <Item.SecondaryText style={[a.text_sm, a.leading_snug]}>
          {body}
        </Item.SecondaryText>
        {url ? (
          <Text
            numberOfLines={1}
            style={[
              a.text_sm,
              a.leading_snug,
              a.font_medium,
              {color: t.palette.primary_500},
            ]}>
            {domain ? (
              <Trans>Open link ({domain})</Trans>
            ) : (
              <Trans>Open link</Trans>
            )}
          </Text>
        ) : null}
        <Item.Timestamp date={notification.indexedAt} />
      </Item.Content>
    </>
  )

  if (url) {
    return (
      <Item.Root
        href={url}
        isRead={notification.isRead}
        label={accessibilityLabel}
        hint={l`Opens link`}
        accessibilityRole="link"
        testID={`notification-systemNotice-${notification.id}`}>
        {content}
      </Item.Root>
    )
  }

  return (
    <View
      testID={`notification-systemNotice-${notification.id}`}
      accessible
      accessibilityRole={isWarning ? 'alert' : 'text'}
      accessibilityLabel={accessibilityLabel}
      accessibilityHint=""
      style={[
        a.flex_row,
        a.align_start,
        a.w_full,
        a.py_md,
        {
          gap: Item.ROW_GAP,
          paddingHorizontal: Item.ROW_GUTTER,
          backgroundColor,
        },
      ]}>
      {content}
    </View>
  )
}
