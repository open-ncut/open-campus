import {type AtUriString} from '@atproto/syntax'
import {useMutation, useQueryClient} from '@tanstack/react-query'

import {updatePostShadow} from '#/state/cache/post-shadow'
import {usePdsClient} from '#/state/session'
import {
  main as socialOpencampusFeedEndPoll,
} from '#/lexicons/social/opencampus/feed/endPoll'
import {
  main as socialOpencampusFeedVotePoll,
} from '#/lexicons/social/opencampus/feed/votePoll'

export function useVotePollMutation() {
  const client = usePdsClient()
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: async ({post, option}: {post: string; option: number}) => {
      const data = await client.call(socialOpencampusFeedVotePoll, {
        post: post as AtUriString,
        option,
      })
      return {post, poll: data.poll}
    },
    onSuccess: ({post, poll}) => {
      updatePostShadow(queryClient, post, {poll})
    },
  })
}

export function useEndPollMutation() {
  const client = usePdsClient()
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: async ({post}: {post: string}) => {
      const data = await client.call(socialOpencampusFeedEndPoll, {
        post: post as AtUriString,
      })
      return {post, poll: data.poll}
    },
    onSuccess: ({post, poll}) => {
      updatePostShadow(queryClient, post, {poll})
    },
  })
}
