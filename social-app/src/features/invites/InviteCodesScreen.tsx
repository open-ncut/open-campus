import {useState} from 'react'
import {View} from 'react-native'
import {Trans, useLingui} from '@lingui/react/macro'
import {type NativeStackScreenProps} from '@react-navigation/native-stack'
import {useQueryClient} from '@tanstack/react-query'

import {CampusXrpcError} from '#/lib/campus-xrpc'
import {useHaptics} from '#/lib/haptics'
import {type CommonNavigatorParams} from '#/lib/routes/types'
import {formatDateTime} from '#/lib/strings/time'
import {useSession} from '#/state/session'
import * as SettingsList from '#/screens/Settings/components/SettingsList'
import {atoms as a, useTheme} from '#/alf'
import {Admonition} from '#/components/Admonition'
import {Button, ButtonIcon, ButtonText} from '#/components/Button'
import {PlusLarge_Stroke2_Corner0_Rounded as PlusIcon} from '#/components/icons/Plus'
import {Ticket_Stroke2_Corner0_Rounded as TicketIcon} from '#/components/icons/Ticket'
import * as Layout from '#/components/Layout'
import {Loader} from '#/components/Loader'
import * as Prompt from '#/components/Prompt'
import * as Toast from '#/components/Toast'
import {Text} from '#/components/Typography'
import {
  type CreateInviteResponse,
  getInviteCodeStatus,
  type InviteCodeSummary,
} from './api'
import {InviteCodeRow} from './components/InviteCodeRow'
import {IssuedSecretsCard} from './components/IssuedSecretsCard'
import {formatInviteError} from './errors'
import {
  inviteStatusQueryKey,
  useCreateInviteMutation,
  useInfiniteInviteStatusQuery,
  useRevokeInviteMutation,
} from './queries'

type Props = NativeStackScreenProps<CommonNavigatorParams, 'InviteCodes'>

export function InviteCodesScreen({}: Props) {
  const t = useTheme()
  const {t: l, i18n} = useLingui()
  const haptics = useHaptics()
  const {currentAccount} = useSession()
  const queryClient = useQueryClient()
  const revokePromptControl = Prompt.usePromptControl()

  const [issuedSecrets, setIssuedSecrets] = useState<CreateInviteResponse[]>([])
  const [pendingRevokeItem, setPendingRevokeItem] =
    useState<InviteCodeSummary | null>(null)
  const [revokingId, setRevokingId] = useState<string | null>(null)
  const [mountTimeMs] = useState(() => Date.now())

  const statusQuery = useInfiniteInviteStatusQuery()
  const createMutation = useCreateInviteMutation()
  const revokeMutation = useRevokeInviteMutation()

  const handleCreate = () => {
    createMutation.mutate(undefined, {
      onSuccess: data => {
        setIssuedSecrets(prev => [
          data,
          ...prev.filter(item => item.id !== data.id),
        ])
        haptics.success()
        Toast.show(l`Invite code generated`, {type: 'success'})
      },
      onError: err => {
        haptics.error()
        Toast.show(
          formatInviteError(
            i18n,
            err,
            l`Could not generate invite code. Please try again.`,
          ),
          {type: 'error'},
        )
      },
    })
  }

  const handleConfirmRevoke = () => {
    if (!pendingRevokeItem) return
    const targetId = pendingRevokeItem.id
    setRevokingId(targetId)
    revokeMutation.mutate(targetId, {
      onSuccess: () => {
        setIssuedSecrets(prev => prev.filter(item => item.id !== targetId))
        haptics.confirm()
        Toast.show(l`Invite code revoked`, {type: 'success'})
      },
      onError: err => {
        haptics.error()
        Toast.show(
          formatInviteError(
            i18n,
            err,
            l`Could not revoke invite code. Please try again.`,
          ),
          {type: 'error'},
        )
        if (err instanceof CampusXrpcError && err.status === 409) {
          void queryClient.invalidateQueries({
            queryKey: inviteStatusQueryKey(currentAccount?.did),
          })
        }
      },
      onSettled: () => {
        setRevokingId(null)
      },
    })
  }

  const formatDate = (iso: string) => {
    if (Number.isNaN(Date.parse(iso))) {
      return iso
    }
    return formatDateTime(i18n, iso, {
      year: 'numeric',
      month: 'numeric',
      day: 'numeric',
      hour: '2-digit',
      minute: '2-digit',
    })
  }

  const pages = statusQuery.data?.pages ?? []
  const statusData = pages[0]
  const codes = pages.flatMap(page => page.codes)
  const limit = statusData?.limit ?? 2
  const remaining = statusData?.remaining ?? 0
  const used = Math.max(0, limit - remaining)
  const canCreate = !!statusData && remaining > 0 && !createMutation.isPending
  const nowMs = statusQuery.dataUpdatedAt || mountTimeMs

  return (
    <Layout.Screen testID="InviteCodesScreen">
      <Layout.Header.Outer>
        <Layout.Header.BackButton />
        <Layout.Header.Content>
          <Layout.Header.TitleText>
            <Trans>Invite codes</Trans>
          </Layout.Header.TitleText>
        </Layout.Header.Content>
        <Layout.Header.Slot />
      </Layout.Header.Outer>

      <Layout.Content>
        <SettingsList.Container>
          <SettingsList.Group iconInset={false}>
            <SettingsList.ItemIcon icon={TicketIcon} />
            <SettingsList.ItemText style={[a.font_semi_bold]}>
              <Trans>Monthly invite quota</Trans>
            </SettingsList.ItemText>
            <View style={[a.w_full, a.gap_md]}>
              {statusQuery.isLoading ? (
                <View style={[a.py_md, a.align_center]}>
                  <Loader size="lg" />
                </View>
              ) : statusQuery.isError ? (
                <View style={[a.gap_sm]}>
                  <Admonition type="error">
                    {formatInviteError(
                      i18n,
                      statusQuery.error,
                      l`Could not load invite codes. Please try again.`,
                    )}
                  </Admonition>
                  <Button
                    testID="retryInviteStatusButton"
                    label={l`Retry`}
                    size="small"
                    color="secondary"
                    onPress={() => void statusQuery.refetch()}>
                    <ButtonText>
                      <Trans>Retry</Trans>
                    </ButtonText>
                  </Button>
                </View>
              ) : statusData ? (
                <>
                  <View style={[a.gap_xs]}>
                    <Text style={[a.text_sm, t.atoms.text_contrast_medium]}>
                      <Trans>Current period: {statusData.period}</Trans>
                    </Text>
                    <Text style={[a.text_md, a.font_semi_bold, t.atoms.text]}>
                      <Trans>
                        Created {used} / {limit}, {remaining} remaining this
                        month
                      </Trans>
                    </Text>
                    <Text
                      style={[
                        a.text_sm,
                        a.leading_snug,
                        t.atoms.text_contrast_medium,
                      ]}>
                      <Trans>
                        Each invite code works once and expires after 30 days.
                        Revoking an unused code does not restore monthly quota.
                      </Trans>
                    </Text>
                  </View>

                  <Button
                    testID="createInviteButton"
                    label={l`Generate invite code`}
                    size="large"
                    color="primary"
                    disabled={!canCreate}
                    onPress={handleCreate}>
                    {createMutation.isPending ? (
                      <ButtonIcon icon={Loader} />
                    ) : (
                      <ButtonIcon icon={PlusIcon} />
                    )}
                    <ButtonText>
                      <Trans>Generate invite code</Trans>
                    </ButtonText>
                  </Button>
                </>
              ) : null}
            </View>
          </SettingsList.Group>

          {issuedSecrets.length > 0 && (
            <SettingsList.Item>
              <IssuedSecretsCard
                secrets={issuedSecrets}
                formatDate={formatDate}
              />
            </SettingsList.Item>
          )}

          <SettingsList.Divider />

          <SettingsList.Group iconInset={false}>
            <SettingsList.ItemText style={[a.font_semi_bold]}>
              <Trans>Generated invite codes</Trans>
            </SettingsList.ItemText>
            <View style={[a.w_full]}>
              {statusData && codes.length === 0 ? (
                <Text style={[a.text_sm, t.atoms.text_contrast_medium]}>
                  <Trans>No invite codes yet.</Trans>
                </Text>
              ) : statusData ? (
                <>
                  {codes.map((item, index) => (
                    <InviteCodeRow
                      key={item.id}
                      item={item}
                      status={getInviteCodeStatus(item, nowMs)}
                      formatDate={formatDate}
                      isRevoking={revokingId === item.id}
                      showDivider={index > 0}
                      onRequestRevoke={() => {
                        setPendingRevokeItem(item)
                        revokePromptControl.open()
                      }}
                    />
                  ))}
                  {statusQuery.hasNextPage && (
                    <View style={[a.pt_md]}>
                      <Button
                        testID="loadMoreInviteCodesButton"
                        label={l`Load more`}
                        size="small"
                        color="secondary"
                        disabled={statusQuery.isFetchingNextPage}
                        onPress={() => void statusQuery.fetchNextPage()}>
                        {statusQuery.isFetchingNextPage ? (
                          <ButtonIcon icon={Loader} />
                        ) : null}
                        <ButtonText>
                          <Trans>Load more</Trans>
                        </ButtonText>
                      </Button>
                    </View>
                  )}
                </>
              ) : null}
            </View>
          </SettingsList.Group>
        </SettingsList.Container>
      </Layout.Content>

      <Prompt.Basic
        control={revokePromptControl}
        title={l`Revoke invite code?`}
        description={l`Code ${pendingRevokeItem?.prefix ?? ''}-****-**** will stop working immediately, and revoking it will not restore your monthly quota.`}
        confirmButtonCta={l`Revoke`}
        cancelButtonCta={l`Cancel`}
        confirmButtonColor="negative"
        onConfirm={handleConfirmRevoke}
        onClose={() => setPendingRevokeItem(null)}
      />
    </Layout.Screen>
  )
}
