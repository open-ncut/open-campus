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
  utils,
} from '#/alf'
import {Button, ButtonIcon} from '#/components/Button'
import {useInteractionState} from '#/components/hooks/useInteractionState'
import {Image_Stroke2_Corner2_Rounded as ImageIcon} from '#/components/icons/Image'
import {TimesLarge_Stroke2_Corner0_Rounded as XIcon} from '#/components/icons/Times'
import {Image} from '#/components/images/AuthenticatedImage'
import {IS_ANDROID, IS_WEB} from '#/env'
import {POLL_MAX_OPTION_CHARS} from '../validation'

const FIELD_HEIGHT = 44
const IMAGE_SIZE = 44

export function PollOptionField({
  index,
  option,
  canRemove,
  onChangeText,
  onPickImage,
  onRemoveImage,
  onRemove,
}: {
  index: number
  option: PollOptionDraft
  canRemove: boolean
  onChangeText: (value: string) => void
  onPickImage: () => void
  onRemoveImage: () => void
  onRemove: () => void
}) {
  const t = useTheme()
  const {t: l} = useLingui()
  const haptics = useHaptics()
  const {fonts} = useAlf()
  const [focused, setFocused] = useState(false)
  const {
    state: hovered,
    onIn: onHoverIn,
    onOut: onHoverOut,
  } = useInteractionState()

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
    <View style={[a.flex_row, a.align_center, a.gap_sm]}>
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
          style={({pressed}) => [
            a.w_full,
            a.h_full,
            a.align_center,
            a.justify_center,
            a.border,
            a.rounded_xs,
            a.overflow_hidden,
            t.atoms.bg_contrast_50,
            t.atoms.border_contrast_low,
            pressed && {
              borderColor: t.palette.primary_500,
              backgroundColor: t.palette.primary_25,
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
            <ImageIcon width={18} height={18} fill={t.palette.contrast_500} />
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
              a.rounded_2xs,
              {
                top: 2,
                right: 2,
                width: 18,
                height: 18,
                zIndex: 1,
                backgroundColor: utils.alpha(t.palette.black, 0.75),
              },
            ]}>
            <XIcon width={10} height={10} fill={t.palette.white} />
          </Pressable>
        ) : null}
      </View>

      <View
        {...(IS_WEB
          ? {
              onMouseEnter: onHoverIn,
              onMouseLeave: onHoverOut,
            }
          : {})}
        style={[
          a.flex_1,
          a.flex_row,
          a.align_center,
          a.border,
          a.rounded_xs,
          t.atoms.bg_contrast_50,
          t.atoms.border_contrast_low,
          hovered && t.atoms.border_contrast_medium,
          focused && {
            backgroundColor: t.palette.primary_25,
            borderColor: t.palette.primary_500,
          },
          {
            height: FIELD_HEIGHT,
            paddingRight: 6,
          },
        ]}>
        <TextInput
          accessibilityLabel={label}
          accessibilityHint={l`Up to 25 characters`}
          autoCapitalize="none"
          autoCorrect={false}
          cursorColor={t.palette.primary_500}
          selectionColor={
            IS_ANDROID
              ? utils.alpha(t.palette.primary_500, 0.35)
              : t.palette.primary_500
          }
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
            shape="square"
            size="tiny"
            style={[a.rounded_2xs]}
            onPress={() => {
              haptics.tap()
              onRemove()
            }}>
            <ButtonIcon icon={XIcon} />
          </Button>
        ) : null}
      </View>
    </View>
  )
}
