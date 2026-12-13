import {useState} from 'react'
import {Pressable, TextInput, View} from 'react-native'
import {useLingui} from '@lingui/react/macro'

import {useHaptics} from '#/lib/haptics'
import {type PollOptionDraft} from '#/view/com/composer/state/composer'
import {
  applyFonts,
  atoms as a,
  type MutableTextStyle,
  useAlf,
  useTheme,
} from '#/alf'
import {Button, ButtonIcon} from '#/components/Button'
import {CirclePlus_Stroke2_Corner0_Rounded as PlusIcon} from '#/components/icons/CirclePlus'
import {Image_Stroke2_Corner2_Rounded as ImageIcon} from '#/components/icons/Image'
import {TimesLarge_Stroke2_Corner0_Rounded as XIcon} from '#/components/icons/Times'
import {Image} from '#/components/images/AuthenticatedImage'
import {POLL_MAX_OPTION_CHARS} from '../validation'

const FIELD_HEIGHT = 56
const IMAGE_SIZE = 48

export function PollOptionField({
  index,
  option,
  canRemove,
  canAdd,
  canAddMore,
  onChangeText,
  onPickImage,
  onRemoveImage,
  onAdd,
  onRemove,
}: {
  index: number
  option: PollOptionDraft
  canRemove: boolean
  canAdd: boolean
  canAddMore: boolean
  onChangeText: (value: string) => void
  onPickImage: () => void
  onRemoveImage: () => void
  onAdd: () => void
  onRemove: () => void
}) {
  const t = useTheme()
  const {t: l} = useLingui()
  const haptics = useHaptics()
  const {fonts} = useAlf()
  const [focused, setFocused] = useState(false)

  const optionNumber = index + 1
  const label = l`Poll option ${optionNumber}`
  const placeholder = l`Option ${optionNumber}`
  const imageUri = option.image
    ? (option.image.transformed?.path ?? option.image.source.path)
    : undefined

  const inputStyle: MutableTextStyle = {
    flex: 1,
    minWidth: 0,
    height: '100%',
    paddingHorizontal: 12,
    paddingVertical: 0,
    fontSize: a.text_md.fontSize,
    lineHeight: 20,
    color: t.atoms.text.color,
    backgroundColor: 'transparent',
    textAlignVertical: 'center',
  }
  applyFonts(inputStyle, fonts.family)
  if (inputStyle.fontSize) {
    inputStyle.fontSize = Math.round(
      inputStyle.fontSize * fonts.scaleMultiplier,
    )
  }

  return (
    <View style={[a.flex_row, a.align_center, a.gap_md]}>
      <View
        style={[
          a.relative,
          {
            width: IMAGE_SIZE,
            height: IMAGE_SIZE,
          },
        ]}>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={
            imageUri
              ? l`Change image for option ${optionNumber}`
              : l`Add image to option ${optionNumber}`
          }
          accessibilityHint={
            imageUri
              ? l`Opens photo library to replace this option image`
              : l`Opens photo library to add an image to this option`
          }
          onPress={() => {
            haptics.tap()
            onPickImage()
          }}
          style={[
            a.w_full,
            a.h_full,
            a.align_center,
            a.justify_center,
            a.rounded_sm,
            a.overflow_hidden,
            {
              backgroundColor: t.palette.contrast_50,
            },
          ]}>
          {imageUri ? (
            <Image
              source={{uri: imageUri}}
              style={[a.w_full, a.h_full]}
              contentFit="cover"
              accessible={false}
              accessibilityIgnoresInvertColors
              cachePolicy="none"
              autoplay={false}
            />
          ) : (
            <ImageIcon width={20} height={20} fill={t.palette.contrast_400} />
          )}
        </Pressable>
        {imageUri ? (
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={l`Remove image from option ${optionNumber}`}
            accessibilityHint={l`Removes the image from this option`}
            hitSlop={4}
            onPress={() => {
              haptics.tap()
              onRemoveImage()
            }}
            style={[
              a.absolute,
              a.align_center,
              a.justify_center,
              a.rounded_full,
              {
                top: 2,
                right: 2,
                width: 20,
                height: 20,
                zIndex: 1,
                backgroundColor: 'rgba(0, 0, 0, 0.75)',
              },
            ]}>
            <XIcon width={12} height={12} fill={t.palette.white} />
          </Pressable>
        ) : null}
      </View>

      <View
        style={[
          a.flex_1,
          a.flex_row,
          a.align_center,
          a.border,
          t.atoms.border_contrast_low,
          a.rounded_sm,
          {
            height: FIELD_HEIGHT,
            paddingLeft: 16,
            paddingRight: 4,
            borderColor: focused
              ? t.palette.primary_500
              : t.atoms.border_contrast_low.borderColor,
          },
        ]}>
        <TextInput
          accessibilityLabel={label}
          accessibilityHint={l`Up to 25 characters`}
          autoCapitalize="none"
          autoCorrect={false}
          keyboardAppearance={t.name === 'light' ? 'light' : 'dark'}
          maxLength={POLL_MAX_OPTION_CHARS}
          onBlur={() => setFocused(false)}
          onChangeText={onChangeText}
          onFocus={() => setFocused(true)}
          placeholder={placeholder}
          placeholderTextColor={t.palette.contrast_500}
          spellCheck={false}
          style={inputStyle}
          value={option.text}
        />
        {canRemove ? (
          <Button
            label={l`Remove option ${optionNumber}`}
            color="secondary"
            shape="round"
            size="tiny"
            onPress={() => {
              haptics.tap()
              onRemove()
            }}>
            <ButtonIcon icon={XIcon} />
          </Button>
        ) : null}
      </View>

      {canAdd && canAddMore ? (
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={l`Add option`}
          accessibilityHint={l`Adds another poll option`}
          hitSlop={8}
          onPress={() => {
            haptics.tap()
            onAdd()
          }}
          style={[a.align_center, a.justify_center, {width: 32, height: 32}]}>
          <PlusIcon width={24} height={24} fill={t.palette.primary_500} />
        </Pressable>
      ) : (
        <View style={{width: 32, height: 32}} />
      )}
    </View>
  )
}
