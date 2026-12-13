import {useRef, useState} from 'react'
import {View} from 'react-native'
import {Trans, useLingui} from '@lingui/react/macro'
import {type NativeStackScreenProps} from '@react-navigation/native-stack'
import {useQueryClient} from '@tanstack/react-query'

import {useHaptics} from '#/lib/haptics'
import {type CommonNavigatorParams} from '#/lib/routes/types'
import {logger} from '#/logger'
import {
  usePreferencesQuery,
  useRemoveMutedWordsMutation,
  useUpsertMutedWordsMutation,
} from '#/state/queries/preferences'
import * as SettingsList from '#/screens/Settings/components/SettingsList'
import {atoms as a, useTheme} from '#/alf'
import {Admonition} from '#/components/Admonition'
import {Button, ButtonIcon, ButtonText} from '#/components/Button'
import {useGlobalDialogsControlContext} from '#/components/dialogs/Context'
import * as Toggle from '#/components/forms/Toggle'
import {Check_Stroke2_Corner0_Rounded as CheckIcon} from '#/components/icons/Check'
import {EyeSlash_Stroke2_Corner0_Rounded as EyeSlashIcon} from '#/components/icons/EyeSlash'
import {Filter_Stroke2_Corner0_Rounded as FilterIcon} from '#/components/icons/Filter'
import {PlusSmall_Stroke2_Corner0_Rounded as PlusIcon} from '#/components/icons/Plus'
import * as Layout from '#/components/Layout'
import {Loader} from '#/components/Loader'
import * as Toast from '#/components/Toast'
import {Text} from '#/components/Typography'
import {
  contentFilterPrefQueryKey,
  useContentFilterPrefQuery,
  useSetContentFilterPrefMutation,
} from './queries'

const PRESET_MUTED_WORDS = ['代课', '代写', '跑腿', '刷课'] as const

type Props = NativeStackScreenProps<
  CommonNavigatorParams,
  'ContentFiltersSettings'
>

export function ContentFiltersSettingsScreen({}: Props) {
  const t = useTheme()
  const {i18n, t: l} = useLingui()
  const haptics = useHaptics()
  const {mutedWordsDialogControl} = useGlobalDialogsControlContext()

  const queryClient = useQueryClient()
  const {
    data: contentFilterPref,
    isLoading: isContentFilterLoading,
    isError: isContentFilterError,
    refetch: refetchContentFilter,
  } = useContentFilterPrefQuery()
  const {
    mutateAsync: setContentFilterPref,
    variables: optimisticContentFilterPref,
    isPending: isSavingContentFilter,
    reset: resetContentFilterMutation,
  } = useSetContentFilterPrefMutation()
  const isSavingContentFilterRef = useRef(false)

  const {
    data: preferences,
    isLoading: isPreferencesLoading,
    isError: isPreferencesError,
    refetch: refetchPreferences,
  } = usePreferencesQuery()
  const {mutateAsync: upsertMutedWords} = useUpsertMutedWordsMutation()
  const {mutateAsync: removeMutedWords} = useRemoveMutedWordsMutation()
  const [pendingPreset, setPendingPreset] = useState<string | null>(null)
  const pendingPresetRef = useRef<string | null>(null)

  const hideUnfollowedSynced = Boolean(
    isSavingContentFilter
      ? (optimisticContentFilterPref?.hideUnfollowedSynced ??
          contentFilterPref?.hideUnfollowedSynced)
      : contentFilterPref?.hideUnfollowedSynced,
  )

  const mutedWords = preferences?.moderationPrefs.mutedWords ?? []
  const hasLoadError = isContentFilterError || isPreferencesError

  const onRetryLoad = () => {
    if (isContentFilterError) {
      void refetchContentFilter()
    }
    if (isPreferencesError) {
      void refetchPreferences()
    }
  }

  const onToggleHideUnfollowedSynced = async (value: boolean) => {
    if (
      isContentFilterLoading ||
      isSavingContentFilter ||
      isSavingContentFilterRef.current
    ) {
      return
    }

    haptics.toggle(value)
    isSavingContentFilterRef.current = true
    try {
      await setContentFilterPref({hideUnfollowedSynced: value})
    } catch (err) {
      const e = err as Error
      logger.error('Failed to update content filter preference', {message: e})
      haptics.error()
      resetContentFilterMutation()
      void queryClient.invalidateQueries({
        queryKey: contentFilterPrefQueryKey,
      })
      Toast.show(l`Could not save settings. Please try again.`, {
        type: 'error',
      })
    } finally {
      isSavingContentFilterRef.current = false
    }
  }

  const onTogglePresetWord = async (preset: string) => {
    if (
      isPreferencesLoading ||
      pendingPreset !== null ||
      pendingPresetRef.current !== null
    ) {
      return
    }

    const matchedEntries = mutedWords.filter(
      word => word.value === preset && word.targets.includes('content'),
    )
    const isActive = matchedEntries.length > 0

    haptics.toggle(!isActive)
    pendingPresetRef.current = preset
    setPendingPreset(preset)
    try {
      if (isActive) {
        await removeMutedWords(matchedEntries)
      } else {
        await upsertMutedWords([
          {value: preset, targets: ['content'], actorTarget: 'all'},
        ])
      }
    } catch (err) {
      const e = err as Error
      logger.error('Failed to update preset muted word', {
        preset,
        action: isActive ? 'remove' : 'add',
        message: e,
      })
      haptics.error()
      Toast.show(l`Could not update muted word. Please try again.`, {
        type: 'error',
      })
    } finally {
      pendingPresetRef.current = null
      setPendingPreset(null)
    }
  }

  return (
    <Layout.Screen testID="contentFiltersSettingsScreen">
      <Layout.Header.Outer>
        <Layout.Header.BackButton />
        <Layout.Header.Content>
          <Layout.Header.TitleText>
            <Trans>Content filters</Trans>
          </Layout.Header.TitleText>
        </Layout.Header.Content>
        <Layout.Header.Slot />
      </Layout.Header.Outer>
      <Layout.Content>
        <SettingsList.Container>
          {hasLoadError && (
            <SettingsList.Item>
              <View style={[a.w_full, a.gap_sm]}>
                <Admonition type="error">
                  <Trans>
                    Could not load content filter settings. Please try again.
                  </Trans>
                </Admonition>
                <Button
                  testID="contentFiltersRetryBtn"
                  label={l`Retry`}
                  size="small"
                  color="secondary"
                  onPress={onRetryLoad}>
                  <ButtonText>
                    <Trans>Retry</Trans>
                  </ButtonText>
                </Button>
              </View>
            </SettingsList.Item>
          )}

          <Toggle.Item
            type="checkbox"
            name="hide_unfollowed_synced"
            label={l`Hide synced posts from unfollowed accounts`}
            value={hideUnfollowedSynced}
            disabled={isContentFilterLoading || isSavingContentFilter}
            onChange={value => void onToggleHideUnfollowedSynced(value)}>
            <SettingsList.Item>
              <SettingsList.ItemIcon icon={EyeSlashIcon} />
              <SettingsList.ItemText>
                <Trans>Hide synced posts from unfollowed accounts</Trans>
              </SettingsList.ItemText>
              <Toggle.Platform />
            </SettingsList.Item>
          </Toggle.Item>
          <SettingsList.Item>
            <Admonition type="info" style={[a.flex_1]}>
              <Trans>
                Only hides external synced posts from accounts you do not
                follow. Synced accounts you follow remain visible.
              </Trans>
            </Admonition>
          </SettingsList.Item>

          <SettingsList.Divider />

          <SettingsList.Group iconInset={false}>
            <SettingsList.ItemIcon icon={FilterIcon} />
            <SettingsList.ItemText style={[a.font_semi_bold]}>
              <Trans>Suggested campus muted words</Trans>
            </SettingsList.ItemText>
            <View style={[a.w_full, a.gap_md]}>
              <Text
                style={[
                  a.text_sm,
                  a.leading_snug,
                  t.atoms.text_contrast_medium,
                ]}>
                <Trans>
                  Tap to add or remove common campus spam keywords from your
                  muted words.
                </Trans>
              </Text>
              <View style={[a.flex_row, a.flex_wrap, a.gap_sm]}>
                {PRESET_MUTED_WORDS.map(preset => {
                  const isActive = mutedWords.some(
                    word =>
                      word.value === preset && word.targets.includes('content'),
                  )
                  const isPending = pendingPreset === preset
                  const isDisabled =
                    isPreferencesLoading || pendingPreset !== null

                  return (
                    <Button
                      key={preset}
                      testID={`presetMutedWord-${preset}`}
                      color={isActive ? 'primary' : 'secondary'}
                      size="small"
                      disabled={isDisabled}
                      accessibilityState={{selected: isActive}}
                      label={
                        isActive
                          ? l`Remove muted word ${preset}`
                          : l`Add muted word ${preset}`
                      }
                      onPress={() => void onTogglePresetWord(preset)}>
                      <ButtonIcon
                        icon={
                          isPending ? Loader : isActive ? CheckIcon : PlusIcon
                        }
                        position="left"
                      />
                      <ButtonText>{preset}</ButtonText>
                    </Button>
                  )
                })}
              </View>
            </View>
          </SettingsList.Group>

          <SettingsList.Divider />

          <SettingsList.PressableItem
            testID="contentFiltersMutedWordsBtn"
            label={l`Manage all muted words & tags`}
            onPress={() => mutedWordsDialogControl.open()}>
            <SettingsList.ItemIcon icon={FilterIcon} />
            <SettingsList.ItemText>
              <Trans>Manage all muted words & tags</Trans>
            </SettingsList.ItemText>
            {preferences && (
              <SettingsList.BadgeText>
                {i18n.number(mutedWords.length)}
              </SettingsList.BadgeText>
            )}
            <SettingsList.Chevron />
          </SettingsList.PressableItem>
        </SettingsList.Container>
      </Layout.Content>
    </Layout.Screen>
  )
}
