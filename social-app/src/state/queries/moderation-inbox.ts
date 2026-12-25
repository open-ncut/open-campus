import {type Service} from '@atproto/lex'
import {type DidString} from '@atproto/syntax'
import {useLingui} from '@lingui/react/macro'
import {
  type InfiniteData,
  useInfiniteQuery,
  useMutation,
  useQuery,
  useQueryClient,
} from '@tanstack/react-query'

import {MOD_PROXY_SERVICE} from '#/lib/constants'
import {isNetworkError} from '#/lib/strings/errors'
import {matchXrpcError} from '#/lib/xrpc-error'
import {logger} from '#/logger'
import {STALE} from '#/state/queries'
import {createQueryKey} from '#/state/queries/util'
import {useAppviewClient, useSession} from '#/state/session'
import * as Toast from '#/components/Toast'
import {OPEN_CAMPUS_CLOSED} from '#/env'
import {type tools} from '#/lexicons'
import {
  main as toolsOzoneInboxAppealActionedSubject,
} from '#/lexicons/tools/ozone/inbox/appealActionedSubject'
import {
  main as toolsOzoneInboxGetAccountStatus,
} from '#/lexicons/tools/ozone/inbox/getAccountStatus'
import {
  main as toolsOzoneInboxGetActionedSubject,
} from '#/lexicons/tools/ozone/inbox/getActionedSubject'
import {
  main as toolsOzoneInboxGetNotificationPreferences,
} from '#/lexicons/tools/ozone/inbox/getNotificationPreferences'
import {
  main as toolsOzoneInboxGetReport,
} from '#/lexicons/tools/ozone/inbox/getReport'
import {
  main as toolsOzoneInboxGetUnreadCount,
} from '#/lexicons/tools/ozone/inbox/getUnreadCount'
import {
  main as toolsOzoneInboxListActionedSubjects,
} from '#/lexicons/tools/ozone/inbox/listActionedSubjects'
import {
  main as toolsOzoneInboxListReports,
} from '#/lexicons/tools/ozone/inbox/listReports'
import {
  main as toolsOzoneInboxPutNotificationPreferences,
} from '#/lexicons/tools/ozone/inbox/putNotificationPreferences'
import {
  main as toolsOzoneInboxUpdateSeen,
} from '#/lexicons/tools/ozone/inbox/updateSeen'

const QUERY_KEY_ROOT = 'moderation-inbox'

function inboxService(labeler?: DidString): Service | null {
  if (OPEN_CAMPUS_CLOSED) return null
  return labeler ? `${labeler}#atproto_labeler` : MOD_PROXY_SERVICE
}

type ReportsFilter = NonNullable<
  tools.ozone.inbox.listReports.$Params['filter']
>
type ActionedSubjectsFilter = NonNullable<
  tools.ozone.inbox.listActionedSubjects.$Params['filter']
>

export function useModerationInboxReportsQuery(filter: ReportsFilter) {
  const client = useAppviewClient()
  const {currentAccount, hasSession} = useSession()
  const did = currentAccount?.did

  return useInfiniteQuery({
    queryKey: createQueryKey(QUERY_KEY_ROOT, {
      did,
      endpoint: 'reports',
      filter,
    }),
    queryFn: async ({pageParam}) =>
      await client.call(
        toolsOzoneInboxListReports,
        {filter, limit: 100, cursor: pageParam},
        {service: inboxService()},
      ),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: lastPage => lastPage.cursor,
    staleTime: STALE.MINUTES.ONE,
    enabled: hasSession && !!did,
  })
}

export function useModerationInboxReportQuery({
  moderationService,
  id,
}: {
  moderationService?: DidString
  id?: number
}) {
  const client = useAppviewClient()
  const {currentAccount, hasSession} = useSession()
  const did = currentAccount?.did

  return useQuery({
    queryKey: createQueryKey(QUERY_KEY_ROOT, {
      did,
      endpoint: 'report',
      moderationService,
      id,
    }),
    queryFn: async () => {
      if (!moderationService || id === undefined) {
        throw new Error('Missing moderation service or report ID')
      }
      return await client.call(
        toolsOzoneInboxGetReport,
        {id},
        {service: inboxService(moderationService)},
      )
    },
    staleTime: STALE.MINUTES.ONE,
    enabled: hasSession && !!did && !!moderationService && id !== undefined,
  })
}

export function useModerationInboxActionedSubjectsQuery(
  filter: ActionedSubjectsFilter,
) {
  const client = useAppviewClient()
  const {currentAccount, hasSession} = useSession()
  const did = currentAccount?.did

  return useInfiniteQuery({
    queryKey: createQueryKey(QUERY_KEY_ROOT, {
      did,
      endpoint: 'actionedSubjects',
      filter,
    }),
    queryFn: async ({pageParam}) =>
      await client.call(
        toolsOzoneInboxListActionedSubjects,
        {filter, limit: 30, cursor: pageParam},
        {service: inboxService()},
      ),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: lastPage => lastPage.cursor,
    staleTime: STALE.MINUTES.ONE,
    enabled: hasSession && !!did,
  })
}

export function useModerationInboxAccountStatusQuery() {
  const client = useAppviewClient()
  const {currentAccount, hasSession} = useSession()
  const did = currentAccount?.did

  return useQuery({
    queryKey: createQueryKey(QUERY_KEY_ROOT, {did, endpoint: 'accountStatus'}),
    queryFn: async () =>
      await client.call(
        toolsOzoneInboxGetAccountStatus,
        {},
        {service: inboxService()},
      ),
    staleTime: STALE.MINUTES.ONE,
    enabled: hasSession && !!did,
  })
}

export function useModerationInboxSubjectQuery({
  moderationService,
  subject,
}: {
  moderationService?: DidString
  subject?: tools.ozone.inbox.getActionedSubject.$Params['subject']
}) {
  const client = useAppviewClient()
  const {currentAccount, hasSession} = useSession()
  const did = currentAccount?.did

  return useInfiniteQuery({
    queryKey: createQueryKey(QUERY_KEY_ROOT, {
      did,
      endpoint: 'subject',
      moderationService,
      subject,
    }),
    queryFn: async ({pageParam}) => {
      if (!moderationService || !subject) {
        throw new Error('Missing moderation service or subject')
      }
      return await client.call(
        toolsOzoneInboxGetActionedSubject,
        {subject, limit: 50, cursor: pageParam},
        {service: inboxService(moderationService)},
      )
    },
    initialPageParam: undefined as string | undefined,
    getNextPageParam: page => page.cursor,
    staleTime: STALE.MINUTES.ONE,
    enabled: hasSession && !!did && !!moderationService && !!subject,
  })
}

export function useAppealModerationInboxSubjectMutation(
  moderationService: DidString,
) {
  const client = useAppviewClient()

  return useMutation({
    mutationFn: async (
      input: tools.ozone.inbox.appealActionedSubject.$InputBody,
    ) =>
      await client.call(toolsOzoneInboxAppealActionedSubject, input, {
        service: inboxService(moderationService),
      }),
    onError: error => {
      if (
        !isNetworkError(error) &&
        !matchXrpcError(error, toolsOzoneInboxAppealActionedSubject)
      ) {
        logger.error('Could not submit moderation inbox appeal', {
          safeMessage: error,
        })
      }
    },
  })
}

/** Refresh after closing the appeal dialog so cache updates cannot dismiss it. */
export function useModerationInboxCacheMutation() {
  const queryClient = useQueryClient()
  const {currentAccount} = useSession()
  const queryKey = createQueryKey(QUERY_KEY_ROOT, {did: currentAccount?.did})

  return async (
    updatedSubject?: tools.ozone.inbox.appealActionedSubject.$OutputBody,
  ) => {
    if (updatedSubject) {
      const subject =
        'did' in updatedSubject.subject &&
        typeof updatedSubject.subject.did === 'string'
          ? updatedSubject.subject.did
          : 'uri' in updatedSubject.subject &&
              typeof updatedSubject.subject.uri === 'string'
            ? updatedSubject.subject.uri
            : undefined
      if (subject) {
        const subjectQueryKey = createQueryKey(QUERY_KEY_ROOT, {
          did: currentAccount?.did,
          endpoint: 'subject',
          moderationService: updatedSubject.src,
          subject,
        })
        await queryClient.cancelQueries({queryKey: subjectQueryKey})
        queryClient.setQueriesData<
          InfiniteData<tools.ozone.inbox.getActionedSubject.$OutputBody>
        >({queryKey: subjectQueryKey}, data =>
          data
            ? {
                ...data,
                pages: data.pages.map(page => ({
                  ...page,
                  enforcement: updatedSubject.enforcement,
                  appeal: updatedSubject.appeal,
                  availableActions: updatedSubject.availableActions,
                  isRead: updatedSubject.isRead,
                  updatedAt: updatedSubject.updatedAt,
                })),
              }
            : data,
        )
      }
    }
    await queryClient.invalidateQueries({queryKey})
  }
}

export function useModerationInboxUnreadCountQuery() {
  const client = useAppviewClient()
  const {currentAccount, hasSession} = useSession()
  const did = currentAccount?.did

  return useQuery({
    queryKey: createQueryKey(QUERY_KEY_ROOT, {did, endpoint: 'unreadCount'}),
    queryFn: async () =>
      await client.call(
        toolsOzoneInboxGetUnreadCount,
        {},
        {service: inboxService()},
      ),
    staleTime: STALE.SECONDS.THIRTY,
    enabled: hasSession && !!did,
  })
}

export function useModerationInboxNotificationPreferencesQuery() {
  const client = useAppviewClient()
  const {currentAccount, hasSession} = useSession()
  const did = currentAccount?.did

  return useQuery({
    queryKey: createQueryKey(QUERY_KEY_ROOT, {
      did,
      endpoint: 'notificationPreferences',
    }),
    queryFn: async () =>
      await client.call(
        toolsOzoneInboxGetNotificationPreferences,
        {},
        {service: inboxService()},
      ),
    staleTime: STALE.MINUTES.ONE,
    enabled: hasSession && !!did,
  })
}

export function useUpdateModerationInboxNotificationPreferencesMutation() {
  const {t: l} = useLingui()
  const client = useAppviewClient()
  const queryClient = useQueryClient()
  const {currentAccount} = useSession()
  const queryKey = createQueryKey(QUERY_KEY_ROOT, {
    did: currentAccount?.did,
    endpoint: 'notificationPreferences',
  })

  return useMutation({
    mutationFn: async (
      preferences: tools.ozone.inbox.putNotificationPreferences.$InputBody,
    ) =>
      await client.call(
        toolsOzoneInboxPutNotificationPreferences,
        preferences,
        {service: inboxService()},
      ),
    onMutate: async () => {
      await queryClient.cancelQueries({queryKey})
    },
    onSuccess: data => {
      queryClient.setQueryData(queryKey, data)
    },
    onError: error => {
      if (!isNetworkError(error)) {
        logger.error(
          'Could not update moderation inbox notification settings',
          {
            safeMessage: error,
          },
        )
      }
      Toast.show(l`Could not update notification settings`, {type: 'error'})
    },
  })
}

export function useUpdateModerationInboxSeenMutation({
  silent = false,
}: {
  silent?: boolean
} = {}) {
  const {t: l} = useLingui()
  const client = useAppviewClient()
  const queryClient = useQueryClient()
  const {currentAccount} = useSession()
  const queryKey = createQueryKey(QUERY_KEY_ROOT, {did: currentAccount?.did})

  return useMutation({
    mutationFn: async (input: tools.ozone.inbox.updateSeen.$InputBody) =>
      await client.call(toolsOzoneInboxUpdateSeen, input, {
        service: inboxService(),
      }),
    onSuccess: async () => {
      await queryClient.invalidateQueries({queryKey})
    },
    onError: () => {
      if (silent) return
      Toast.show(l`Failed to mark as read. Please try again.`, {
        type: 'error',
      })
    },
  })
}
