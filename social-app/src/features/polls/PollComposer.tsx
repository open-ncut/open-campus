import {Keyboard, View} from 'react-native'
import {Trans, useLingui} from '@lingui/react/macro'

import {useHaptics} from '#/lib/haptics'
import {useNonReactiveCallback} from '#/lib/hooks/useNonReactiveCallback'
import {usePhotoLibraryPermission} from '#/lib/hooks/usePermissions'
import {openPicker} from '#/lib/media/picker'
import {isCancelledError} from '#/lib/strings/errors'
import {logger} from '#/logger'
import {type ComposerImage, createComposerImage} from '#/state/gallery'
import {type PollDraft} from '#/view/com/composer/state/composer'
import {atoms as a, useTheme} from '#/alf'
import {Button, ButtonIcon, ButtonText} from '#/components/Button'
import {useSheetWrapper} from '#/components/Dialog/sheet-wrapper'
import {PlusLarge_Stroke2_Corner0_Rounded as PlusIcon} from '#/components/icons/Plus'
import {Trash_Stroke2_Corner0_Rounded as TrashIcon} from '#/components/icons/Trash'
import * as Prompt from '#/components/Prompt'
import * as Toast from '#/components/Toast'
import {Text} from '#/components/Typography'
import {IS_NATIVE} from '#/env'
import {PollDurationField} from './components/PollDurationField'
import {PollOptionField} from './components/PollOptionField'
import {
  isPollValid,
  POLL_MAX_DURATION_SECONDS,
  POLL_MAX_OPTIONS,
  POLL_MIN_DURATION_SECONDS,
  POLL_MIN_OPTIONS,
} from './validation'

const DAY_OPTIONS = Array.from({length: 8}, (_, index) => index)
const HOUR_OPTIONS = Array.from({length: 24}, (_, index) => index)
const MINUTE_OPTIONS = Array.from({length: 12}, (_, index) => index * 5)

function clampDuration(seconds: number) {
  return Math.min(
    POLL_MAX_DURATION_SECONDS,
    Math.max(POLL_MIN_DURATION_SECONDS, seconds),
  )
}

export function PollComposer({
  poll,
  onChange,
  onRemove,
}: {
  poll: PollDraft
  onChange: (poll: PollDraft) => void
  onRemove: () => void
}) {
  const t = useTheme()
  const {t: l} = useLingui()
  const haptics = useHaptics()
  const discardPromptControl = Prompt.usePromptControl()
  const {requestPhotoAccessIfNeeded} = usePhotoLibraryPermission()
  const sheetWrapper = useSheetWrapper()

  const valid = isPollValid(poll)
  const hasContent = poll.options.some(
    option => option.text.trim().length > 0 || Boolean(option.image),
  )
  const canAddMore = poll.options.length < POLL_MAX_OPTIONS

  const updateOptionText = (index: number, text: string) => {
    onChange({
      ...poll,
      options: poll.options.map((option, i) =>
        i === index ? {...option, text} : option,
      ),
    })
  }

  const setOptionImage = useNonReactiveCallback(
    (index: number, image: ComposerImage | undefined) => {
      if (index < 0 || index >= poll.options.length) return
      onChange({
        ...poll,
        options: poll.options.map((option, i) => {
          if (i !== index) return option
          return image ? {...option, image} : {text: option.text}
        }),
      })
    },
  )

  const pickOptionImage = async (index: number) => {
    try {
      if (!(await requestPhotoAccessIfNeeded())) {
        return
      }
      if (IS_NATIVE && Keyboard.isVisible()) {
        Keyboard.dismiss()
      }
      const items = await sheetWrapper(
        openPicker({
          selectionLimit: 1,
          allowsMultipleSelection: false,
        }),
      )
      const item = items[0]
      if (!item) {
        return
      }
      const image = await createComposerImage({
        path: item.path,
        width: item.width,
        height: item.height,
        mime: item.mime,
      })
      setOptionImage(index, image)
    } catch (e) {
      if (!isCancelledError(e)) {
        logger.error('Failed to select poll option image', {safeMessage: e})
        Toast.show(l`Could not add image. Please try again.`, {
          type: 'error',
        })
      }
    }
  }

  const addOption = () => {
    if (!canAddMore) return
    haptics.tap()
    onChange({...poll, options: [...poll.options, {text: ''}]})
  }

  const removeOption = (index: number) => {
    if (poll.options.length <= POLL_MIN_OPTIONS) return
    onChange({
      ...poll,
      options: poll.options.filter((_, i) => i !== index),
    })
  }

  const days = Math.floor(poll.durationSeconds / 86400)
  const hours = Math.floor((poll.durationSeconds % 86400) / 3600)
  const minutes = Math.floor((poll.durationSeconds % 3600) / 60)

  const setDuration = ({
    nextDays = days,
    nextHours = hours,
    nextMinutes = minutes,
  }: {
    nextDays?: number
    nextHours?: number
    nextMinutes?: number
  }) => {
    const total = clampDuration(
      nextDays * 86400 + nextHours * 3600 + nextMinutes * 60,
    )
    onChange({...poll, durationSeconds: total})
  }

  const handleRequestRemove = () => {
    haptics.tap()
    if (hasContent) {
      discardPromptControl.open()
      return
    }
    onRemove()
  }

  return (
    <View style={[a.mt_lg, a.gap_sm, a.mb_sm]}>
      <View
        style={[
          a.border,
          t.atoms.border_contrast_low,
          t.atoms.bg,
          a.rounded_xs,
          a.overflow_hidden,
        ]}>
        <View style={[a.p_md, a.gap_sm]}>
          {poll.options.map((option, index) => (
            <PollOptionField
              key={index}
              index={index}
              option={option}
              canRemove={poll.options.length > POLL_MIN_OPTIONS}
              onChangeText={value => updateOptionText(index, value)}
              onPickImage={() => void pickOptionImage(index)}
              onRemoveImage={() => setOptionImage(index, undefined)}
              onRemove={() => removeOption(index)}
            />
          ))}

          {canAddMore ? (
            <Button
              label={l`Add option`}
              accessibilityHint={l`Adds another poll option`}
              color="secondary"
              size="small"
              shape="rectangular"
              onPress={addOption}
              style={[a.self_start, a.rounded_xs]}>
              <ButtonIcon icon={PlusIcon} size="sm" />
              <ButtonText>
                <Trans>Add option</Trans>
              </ButtonText>
            </Button>
          ) : null}
        </View>

        <View
          style={[
            a.border_t,
            t.atoms.border_contrast_low,
            a.p_md,
            a.gap_sm,
          ]}>
          <Text style={[a.text_sm, a.font_medium, t.atoms.text_contrast_medium]}>
            <Trans>Poll length</Trans>
          </Text>
          <View style={[a.flex_row, a.gap_sm]}>
            <PollDurationField
              label={l`Days`}
              value={days}
              options={DAY_OPTIONS}
              onChange={nextDays => setDuration({nextDays})}
            />
            <PollDurationField
              label={l`Hours`}
              value={hours}
              options={HOUR_OPTIONS}
              onChange={nextHours => setDuration({nextHours})}
            />
            <PollDurationField
              label={l`Minutes`}
              value={minutes}
              options={MINUTE_OPTIONS}
              onChange={nextMinutes => setDuration({nextMinutes})}
            />
          </View>
        </View>

        <View
          style={[
            a.border_t,
            t.atoms.border_contrast_low,
            a.px_md,
            a.py_sm,
            a.flex_row,
            a.justify_end,
          ]}>
          <Button
            label={l`Remove poll`}
            accessibilityHint={l`Removes the poll from this post`}
            color="negative_subtle"
            size="small"
            shape="rectangular"
            onPress={handleRequestRemove}
            style={[a.rounded_xs]}>
            <ButtonIcon icon={TrashIcon} size="sm" />
            <ButtonText>
              <Trans>Remove poll</Trans>
            </ButtonText>
          </Button>
        </View>
      </View>

      {!valid && hasContent ? (
        <Text style={[a.text_sm, {color: t.palette.negative_500}]}>
          <Trans>Add 2-4 unique options, each up to 25 characters.</Trans>
        </Text>
      ) : null}

      <Prompt.Basic
        control={discardPromptControl}
        title={l`Discard this poll?`}
        description={l`This will remove your poll options and images from the draft.`}
        confirmButtonCta={l`Discard`}
        confirmButtonColor="negative"
        onConfirm={() => {
          haptics.confirm()
          onRemove()
        }}
      />
    </View>
  )
}
