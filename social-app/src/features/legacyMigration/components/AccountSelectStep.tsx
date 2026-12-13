import {ScrollView, View} from 'react-native'
import {plural} from '@lingui/core/macro'
import {Trans, useLingui} from '@lingui/react/macro'

import {useHaptics} from '#/lib/haptics'
import {UserAvatar} from '#/view/com/util/UserAvatar'
import {atoms as a, useTheme} from '#/alf'
import {Admonition} from '#/components/Admonition'
import {Button, ButtonText} from '#/components/Button'
import {SearchInput} from '#/components/forms/SearchInput'
import * as SegmentedControl from '#/components/forms/SegmentedControl'
import {BaseRadio} from '#/components/forms/Toggle'
import {Loader} from '#/components/Loader'
import {Text} from '#/components/Typography'
import {
  getLegacyPlatformLabel,
  type LegacyPlatform,
} from '#/features/shared/externalMirror'
import {type ShadowCandidate} from '../api'

export type PlatformFilter = 'all' | LegacyPlatform

export function AccountSelectStep({
  platformFilter,
  query,
  shadows,
  selectedShadow,
  isLoading,
  hasLoaded,
  isError,
  errorMessage,
  onChangePlatform,
  onChangeQuery,
  onSubmitSearch,
  onRetry,
  onSelectShadow,
  onNext,
}: {
  platformFilter: PlatformFilter
  query: string
  shadows: ShadowCandidate[]
  selectedShadow: ShadowCandidate | null
  isLoading: boolean
  hasLoaded: boolean
  isError: boolean
  errorMessage?: string
  onChangePlatform: (next: PlatformFilter) => void
  onChangeQuery: (next: string) => void
  onSubmitSearch: () => void
  onRetry: () => void
  onSelectShadow: (item: ShadowCandidate) => void
  onNext: () => void
}) {
  const t = useTheme()
  const {t: l, i18n} = useLingui()
  const haptics = useHaptics()
  const dlxyLabel = getLegacyPlatformLabel(i18n, 'dlxy')
  const xymLabel = getLegacyPlatformLabel(i18n, 'xym')

  return (
    <View style={[a.w_full, a.gap_sm]}>
      <SegmentedControl.Root
        label={l`Filter platform`}
        type="tabs"
        size="small"
        value={platformFilter}
        onChange={val => {
          haptics.tap()
          onChangePlatform(val)
        }}>
        <SegmentedControl.Item value="all" label={l`All`}>
          <SegmentedControl.ItemText>
            <Trans>All</Trans>
          </SegmentedControl.ItemText>
        </SegmentedControl.Item>
        <SegmentedControl.Item value="dlxy" label={dlxyLabel}>
          <SegmentedControl.ItemText>{dlxyLabel}</SegmentedControl.ItemText>
        </SegmentedControl.Item>
        <SegmentedControl.Item value="xym" label={xymLabel}>
          <SegmentedControl.ItemText>{xymLabel}</SegmentedControl.ItemText>
        </SegmentedControl.Item>
      </SegmentedControl.Root>

      <SearchInput
        label={l`Search display name or post content`}
        placeholder={l`Search display name or post content`}
        value={query}
        onChangeText={onChangeQuery}
        onClearText={() => onChangeQuery('')}
        onSubmitEditing={onSubmitSearch}
      />

      <View
        style={[
          a.w_full,
          a.border_t,
          a.border_b,
          t.atoms.border_contrast_low,
          t.atoms.bg,
        ]}>
        {isError ? (
          <View style={[a.py_md, a.gap_sm]}>
            <Admonition type="error">
              {errorMessage || l`Could not load accounts. Please try again.`}
            </Admonition>
            <Button
              label={l`Retry`}
              size="small"
              color="secondary"
              onPress={onRetry}>
              <ButtonText>
                <Trans>Retry</Trans>
              </ButtonText>
            </Button>
          </View>
        ) : isLoading && shadows.length === 0 ? (
          <View style={[a.py_2xl, a.align_center, a.justify_center]}>
            <Loader size="md" />
          </View>
        ) : shadows.length === 0 && hasLoaded ? (
          <View style={[a.py_2xl, a.px_lg, a.align_center]}>
            <Text
              style={[a.text_sm, t.atoms.text_contrast_medium, a.text_center]}>
              <Trans>No linkable accounts found</Trans>
            </Text>
          </View>
        ) : (
          <ScrollView
            style={[{maxHeight: 240}]}
            nestedScrollEnabled
            showsVerticalScrollIndicator
            keyboardShouldPersistTaps="handled">
            {shadows.map((item, idx) => {
              const isSelected =
                selectedShadow?.platform === item.platform &&
                selectedShadow?.externalUid === item.externalUid
              const platform = getLegacyPlatformLabel(i18n, item.platform)
              const postsLabel = i18n._(
                plural(item.postsCount, {one: '# post', other: '# posts'}),
              )
              const statsText =
                item.followersCount > 0
                  ? `${platform} · ${postsLabel} · ${i18n._(
                      plural(item.followersCount, {
                        one: '# follower',
                        other: '# followers',
                      }),
                    )}`
                  : `${platform} · ${postsLabel}`

              return (
                <AccountListRow
                  key={`${item.platform}:${item.externalUid}`}
                  item={item}
                  statsText={statsText}
                  selected={isSelected}
                  showDivider={idx > 0}
                  onPress={() => {
                    haptics.tap()
                    onSelectShadow(item)
                  }}
                />
              )
            })}
          </ScrollView>
        )}
      </View>

      <Button
        label={l`Next`}
        color="primary"
        size="large"
        disabled={!selectedShadow}
        onPress={() => {
          haptics.tap()
          onNext()
        }}>
        <ButtonText>
          <Trans>Next</Trans>
        </ButtonText>
      </Button>
    </View>
  )
}

function AccountListRow({
  item,
  statsText,
  selected,
  showDivider,
  onPress,
}: {
  item: ShadowCandidate
  statsText: string
  selected: boolean
  showDivider: boolean
  onPress: () => void
}) {
  const t = useTheme()
  return (
    <Button
      label={`${item.displayName}, ${statsText}`}
      role="radio"
      accessibilityState={{checked: selected}}
      onPress={onPress}
      style={[a.w_full]}>
      {({hovered, pressed, focused}) => (
        <View
          style={[
            a.w_full,
            a.flex_row,
            a.align_center,
            a.justify_between,
            a.px_sm,
            a.py_sm,
            a.gap_sm,
            {minHeight: 56},
            showDivider && [a.border_t, t.atoms.border_contrast_low],
            selected || hovered || pressed
              ? t.atoms.bg_contrast_25
              : t.atoms.bg,
          ]}>
          <View style={[a.flex_row, a.align_center, a.gap_sm, a.flex_1]}>
            <UserAvatar size={36} avatar={item.avatar} type="user" />
            <View style={[a.flex_1]}>
              <Text
                style={[a.text_md, selected ? a.font_semi_bold : a.font_medium]}
                numberOfLines={1}>
                {item.displayName}
              </Text>
              <Text
                style={[a.text_xs, t.atoms.text_contrast_medium]}
                numberOfLines={1}>
                {statsText}
              </Text>
            </View>
          </View>
          <BaseRadio
            selected={selected}
            hovered={hovered}
            focused={focused}
            disabled={false}
            isInvalid={false}
          />
        </View>
      )}
    </Button>
  )
}
