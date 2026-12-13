import {View} from 'react-native'
import {Trans, useLingui} from '@lingui/react/macro'

import {useHaptics} from '#/lib/haptics'
import {atoms as a, useTheme} from '#/alf'
import {Button, ButtonIcon, ButtonText} from '#/components/Button'
import {BaseRadio} from '#/components/forms/Toggle'
import {Loader} from '#/components/Loader'
import {Text} from '#/components/Typography'
import {type MigrationAction} from '../api'

export function MigrationActionStep({
  hasSession,
  currentHandle,
  action,
  creatingChallenge,
  onSelectAction,
  onCreateChallenge,
}: {
  hasSession: boolean
  currentHandle?: string
  action: MigrationAction
  creatingChallenge: boolean
  onSelectAction: (next: MigrationAction) => void
  onCreateChallenge: () => void
}) {
  const t = useTheme()
  const {t: l} = useLingui()
  const haptics = useHaptics()

  const select = (next: MigrationAction) => {
    haptics.tap()
    onSelectAction(next)
  }

  return (
    <View style={[a.w_full, a.gap_md]}>
      <View
        style={[a.w_full, a.border_t, a.border_b, t.atoms.border_contrast_low]}>
        {hasSession ? (
          <>
            <ActionRadioRow
              selected={action === 'claim_merge'}
              title={l`Merge into current account`}
              desc={l`Move posts and followers into @${currentHandle ?? ''}`}
              showDivider={false}
              onPress={() => select('claim_merge')}
            />
            <ActionRadioRow
              selected={action === 'claim_separate'}
              title={l`Create separate account`}
              desc={l`Create an independent account and keep your existing content`}
              showDivider
              onPress={() => select('claim_separate')}
            />
          </>
        ) : (
          <ActionRadioRow
            selected={action === 'claim_upgrade'}
            title={l`Claim and sign in`}
            desc={l`Set a username and password and carry over your existing content`}
            showDivider={false}
            onPress={() => select('claim_upgrade')}
          />
        )}
        <ActionRadioRow
          selected={action === 'opt_out'}
          title={l`Remove synced content`}
          desc={l`Delete synced posts and stop future syncing`}
          showDivider
          onPress={() => select('opt_out')}
        />
      </View>

      <Button
        label={l`Get verification code`}
        color="primary"
        size="large"
        disabled={creatingChallenge}
        onPress={onCreateChallenge}>
        {creatingChallenge && <ButtonIcon icon={Loader} />}
        <ButtonText>
          <Trans>Get verification code</Trans>
        </ButtonText>
      </Button>
    </View>
  )
}

function ActionRadioRow({
  selected,
  title,
  desc,
  showDivider,
  onPress,
}: {
  selected: boolean
  title: string
  desc: string
  showDivider: boolean
  onPress: () => void
}) {
  const t = useTheme()
  return (
    <Button
      label={title}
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
            a.px_sm,
            a.py_md,
            a.gap_md,
            showDivider && [a.border_t, t.atoms.border_contrast_low],
            selected || hovered || pressed
              ? t.atoms.bg_contrast_25
              : t.atoms.bg,
          ]}>
          <BaseRadio
            selected={selected}
            hovered={hovered}
            focused={focused}
            disabled={false}
            isInvalid={false}
          />
          <View style={[a.flex_1, a.gap_2xs]}>
            <Text
              style={[a.text_md, selected ? a.font_semi_bold : a.font_medium]}>
              {title}
            </Text>
            <Text style={[a.text_xs, t.atoms.text_contrast_medium]}>
              {desc}
            </Text>
          </View>
        </View>
      )}
    </Button>
  )
}
