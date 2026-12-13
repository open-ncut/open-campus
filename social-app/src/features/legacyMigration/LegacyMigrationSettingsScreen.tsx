import {useState} from 'react'
import {View} from 'react-native'
import {Trans, useLingui} from '@lingui/react/macro'
import {type NativeStackScreenProps} from '@react-navigation/native-stack'
import {useQueryClient} from '@tanstack/react-query'

import {useHaptics} from '#/lib/haptics'
import {type CommonNavigatorParams} from '#/lib/routes/types'
import {cleanError} from '#/lib/strings/errors'
import {useSession} from '#/state/session'
import * as SettingsList from '#/screens/Settings/components/SettingsList'
import {atoms as a, useTheme} from '#/alf'
import * as Layout from '#/components/Layout'
import * as Toast from '#/components/Toast'
import {Text} from '#/components/Typography'
import {
  actionLabel,
  type LegacyBinding,
  platformLabel,
  type SyncMode,
} from './api'
import {AccountSelectStep} from './components/AccountSelectStep'
import {ChallengeVerifyStep} from './components/ChallengeVerifyStep'
import {ConnectedAccountsSection} from './components/ConnectedAccountsSection'
import {MigrationActionStep} from './components/MigrationActionStep'
import * as StepAccordion from './components/StepAccordion'
import {
  LEGACY_BINDINGS_RQKEY_ROOT,
  useLegacyBindingsQuery,
  useUpdateLegacySyncModeMutation,
} from './queries'
import {STEP_INDEX, useMigrationFlow} from './useMigrationFlow'

type Props = NativeStackScreenProps<
  CommonNavigatorParams,
  'LegacyMigrationSettings'
>

export function LegacyMigrationSettingsScreen({route, navigation}: Props) {
  const t = useTheme()
  const {t: l, i18n} = useLingui()
  const haptics = useHaptics()
  const queryClient = useQueryClient()
  const {currentAccount, hasSession} = useSession()

  const bindingsQuery = useLegacyBindingsQuery(hasSession)
  const updateBindingMutation = useUpdateLegacySyncModeMutation()
  const [updatingBindingKey, setUpdatingBindingKey] = useState<string | null>(
    null,
  )

  const flow = useMigrationFlow({
    initialPlatform: route.params?.platform,
    initialUid: route.params?.externalUid,
    initialDisplayName: route.params?.displayName,
    onNavigateProfile: handle => navigation.navigate('Profile', {name: handle}),
  })

  const handleUpdateBinding = (
    binding: LegacyBinding,
    patch: {syncMode?: SyncMode; showHeritageBadge?: boolean},
    isDisable = false,
  ) => {
    const key = `${binding.platform}:${binding.externalUid}`
    setUpdatingBindingKey(key)
    updateBindingMutation.mutate(
      {
        platform: binding.platform,
        externalUid: binding.externalUid,
        ...patch,
      },
      {
        onSuccess: () => {
          if (isDisable) {
            haptics.confirm()
            Toast.show(l`Content sync disabled`, {type: 'success'})
          }
        },
        onSettled: () => setUpdatingBindingKey(null),
      },
    )
  }

  return (
    <Layout.Screen>
      <Layout.Header.Outer>
        <Layout.Header.BackButton />
        <Layout.Header.Content>
          <Layout.Header.TitleText>
            <Trans>Linked accounts</Trans>
          </Layout.Header.TitleText>
        </Layout.Header.Content>
        <Layout.Header.Slot />
      </Layout.Header.Outer>

      <Layout.Content>
        <SettingsList.Container>
          <View style={[a.px_xl, a.pb_md]}>
            <Text
              style={[a.text_md, a.leading_snug, t.atoms.text_contrast_medium]}>
              {hasSession ? (
                <Trans>
                  Link your Dora Campus or Campus Meow account to merge past
                  posts or manage sync settings.
                </Trans>
              ) : (
                <Trans>
                  Claim your Dora Campus or Campus Meow account, or request
                  removal of synced content.
                </Trans>
              )}
            </Text>
          </View>

          {hasSession && (
            <>
              <ConnectedAccountsSection
                bindings={bindingsQuery.data ?? []}
                isLoading={bindingsQuery.isLoading}
                isError={bindingsQuery.isError}
                errorMessage={
                  bindingsQuery.error
                    ? cleanError(bindingsQuery.error)
                    : undefined
                }
                updatingKey={updatingBindingKey}
                onRetry={() => {
                  void queryClient.invalidateQueries({
                    queryKey: [LEGACY_BINDINGS_RQKEY_ROOT],
                  })
                  void bindingsQuery.refetch()
                }}
                onUpdate={(binding, patch) =>
                  handleUpdateBinding(binding, patch, false)
                }
                onConfirmDisable={binding =>
                  handleUpdateBinding(binding, {syncMode: 'opt_out'}, true)
                }
              />
              <SettingsList.Divider />
            </>
          )}

          <SettingsList.Group iconInset={false}>
            <SettingsList.ItemText style={[a.font_semi_bold]}>
              {hasSession ? (
                <Trans>Link a new account</Trans>
              ) : (
                <Trans>Claim account</Trans>
              )}
            </SettingsList.ItemText>
            <View style={[a.w_full]}>
              <StepAccordion.Root
                value={flow.activeStep}
                onValueChange={flow.handleStepRollback}>
                <StepAccordion.Item
                  value="account"
                  stepNumber={1}
                  title={l`Select synced account`}
                  summary={
                    flow.activeStep !== 'account' && flow.selectedShadow
                      ? `${flow.selectedShadow.displayName} · ${platformLabel(i18n, flow.selectedShadow.platform)}`
                      : undefined
                  }
                  completed={flow.activeStep !== 'account'}
                  showDivider={false}>
                  <AccountSelectStep
                    platformFilter={flow.platformFilter}
                    query={flow.query}
                    shadows={flow.shadows}
                    selectedShadow={flow.selectedShadow}
                    isLoading={flow.shadowsQuery.isPending}
                    hasLoaded={flow.shadowsQuery.isFetched}
                    isError={flow.shadowsQuery.isError}
                    errorMessage={
                      flow.shadowsQuery.error
                        ? cleanError(flow.shadowsQuery.error)
                        : undefined
                    }
                    onChangePlatform={flow.setPlatformFilter}
                    onChangeQuery={flow.setQuery}
                    onSubmitSearch={flow.submitSearch}
                    onRetry={() => void flow.shadowsQuery.refetch()}
                    onSelectShadow={flow.handleSelectShadow}
                    onNext={() => flow.setActiveStep('action')}
                  />
                </StepAccordion.Item>

                <StepAccordion.Item
                  value="action"
                  stepNumber={2}
                  title={l`Choose action`}
                  summary={
                    flow.activeStep === 'verify'
                      ? actionLabel(i18n, flow.action)
                      : undefined
                  }
                  completed={flow.activeStep === 'verify'}
                  disabled={STEP_INDEX[flow.activeStep] < STEP_INDEX.action}
                  showDivider>
                  <MigrationActionStep
                    hasSession={hasSession}
                    currentHandle={currentAccount?.handle}
                    action={flow.action}
                    creatingChallenge={flow.creatingChallenge}
                    onSelectAction={flow.handleSelectAction}
                    onCreateChallenge={() => void flow.handleCreateChallenge()}
                  />
                </StepAccordion.Item>

                <StepAccordion.Item
                  value="verify"
                  stepNumber={3}
                  title={l`Verify identity`}
                  disabled={STEP_INDEX[flow.activeStep] < STEP_INDEX.verify}
                  showDivider>
                  {flow.challenge && (
                    <ChallengeVerifyStep
                      challenge={flow.challenge}
                      action={flow.action}
                      selectedShadow={flow.selectedShadow}
                      postOptions={flow.postOptions}
                      effectivePostId={flow.effectivePostId}
                      creatingChallenge={flow.creatingChallenge}
                      verifying={flow.verifying}
                      waitingForSync={flow.waitingForSync}
                      verifyError={flow.verifyError}
                      errorField={flow.errorField}
                      newHandle={flow.newHandle}
                      newPassword={flow.newPassword}
                      newDisplayName={flow.newDisplayName}
                      newEmail={flow.newEmail}
                      inviteCode={flow.inviteCode}
                      inviteCodeRequired={flow.inviteCodeRequired}
                      onRegenerate={() => void flow.handleCreateChallenge()}
                      onSelectPost={val => {
                        flow.setSelectedPostId(val)
                        flow.clearVerifyError()
                      }}
                      onChangeHandle={val => {
                        flow.setNewHandle(val)
                        flow.clearErrorFieldIfMatching('handle')
                        flow.clearVerifyError()
                      }}
                      onChangePassword={val => {
                        flow.setNewPassword(val)
                        flow.clearErrorFieldIfMatching('password')
                        flow.clearVerifyError()
                      }}
                      onChangeDisplayName={flow.setNewDisplayName}
                      onChangeEmail={flow.setNewEmail}
                      onChangeInviteCode={val => {
                        flow.setInviteCode(val)
                        flow.clearErrorFieldIfMatching('invite')
                        flow.clearVerifyError()
                      }}
                      onVerifyAndApply={() => void flow.handleVerifyAndApply()}
                    />
                  )}
                </StepAccordion.Item>
              </StepAccordion.Root>
            </View>
          </SettingsList.Group>
        </SettingsList.Container>
      </Layout.Content>
    </Layout.Screen>
  )
}
