import {useEffect, useState} from 'react'
import {Pressable, View} from 'react-native'
import {msg, plural} from '@lingui/core/macro'
import {useLingui} from '@lingui/react'
import {Trans} from '@lingui/react/macro'
import {useQueryClient} from '@tanstack/react-query'

import {useHaptics} from '#/lib/haptics'
import {resolveLocalAssetUrl} from '#/lib/media/localAsset'
import {updatePostShadow} from '#/state/cache/post-shadow'
import {useGetPost} from '#/state/queries/post'
import {useRequireAuth, useSession} from '#/state/session'
import {atoms as a, useTheme} from '#/alf'
import {useFormatDistance} from '#/components/hooks/dates'
import {type CommonProps} from '#/components/Post/Embed/types'
import * as Prompt from '#/components/Prompt'
import * as Toast from '#/components/Toast'
import {Text} from '#/components/Typography'
import {type EmbedType, parseEmbed} from '#/types/bsky/post'
import {PollOptionsView} from './components/PollOptionsView'
import {useEndPollMutation, useVotePollMutation} from './queries'

export function PollEmbed({
  embed,
  post,
  isWithinQuote,
  readOnly,
  style,
}: CommonProps & {
  embed: EmbedType<'poll'>
  readOnly?: boolean
}) {
  const t = useTheme()
  const {_} = useLingui()
  const haptics = useHaptics()
  const queryClient = useQueryClient()
  const {currentAccount} = useSession()
  const requireAuth = useRequireAuth()
  const getPost = useGetPost()
  const formatDistance = useFormatDistance()
  const voteMutation = useVotePollMutation()
  const endMutation = useEndPollMutation()
  const endPromptControl = Prompt.usePromptControl()
  const [failedImageKeys, setFailedImageKeys] = useState<Record<string, true>>(
    {},
  )

  const markImageFailed = (key: string) => {
    setFailedImageKeys(prev => (prev[key] ? prev : {...prev, [key]: true}))
  }

  const view = embed.view
  const optionImages = view.options.map((option, index) => {
    const uri = resolveLocalAssetUrl(option.image?.thumb)
    if (!uri) return undefined
    const key = `${index}:${uri}`
    if (failedImageKeys[key]) return undefined
    return {uri, key}
  })

  const hasOptionImages = optionImages.some(Boolean)
  const totalVotes =
    view.totalVotes ??
    view.options.reduce((sum, option) => sum + (option.votes ?? 0), 0)
  const isClosed = view.isClosed
  const showResults = view.showResults || isClosed
  const isAuthor = !!post && currentAccount?.did === post.author.did
  const isReadOnly = readOnly || isWithinQuote
  const canVote = !isReadOnly && !isClosed && !!post
  const canEnd = !!post && isAuthor && !isClosed && !isReadOnly
  const maxVotes = Math.max(0, ...view.options.map(option => option.votes ?? 0))

  let distance = ''
  if (!isClosed) {
    try {
      distance = formatDistance(new Date(view.closesAt), new Date(), {
        addSuffix: false,
      })
    } catch {
      distance = ''
    }
  }

  useEffect(() => {
    if (isClosed || !post) return
    const refreshPoll = async () => {
      try {
        const fresh = await getPost({uri: post.uri})
        const parsed = parseEmbed(fresh.embed)
        if (parsed.type === 'poll') {
          updatePostShadow(queryClient, post.uri, {poll: parsed.view})
        }
      } catch {
        // The post may have been deleted; the next fetch settles the view.
      }
    }
    const remaining = new Date(view.closesAt).getTime() - Date.now()
    const timer = setTimeout(
      () => void refreshPoll(),
      Math.max(0, Math.min(remaining + 1000, 2_147_000_000)),
    )
    return () => clearTimeout(timer)
  }, [getPost, isClosed, post, queryClient, view.closesAt])

  const onVote = (index: number) => {
    if (!post || !canVote || voteMutation.isPending) return
    haptics.tap()
    requireAuth(() => {
      voteMutation.mutate(
        {post: post.uri, option: index},
        {
          onError: () => {
            haptics.error()
            Toast.show(_(msg`Could not vote. Please try again.`), {
              type: 'error',
            })
          },
        },
      )
    })
  }

  const onEndPoll = () => {
    requireAuth(() => endPromptControl.open())
  }

  const confirmEndPoll = () => {
    if (!post) return
    haptics.confirm()
    endMutation.mutate(
      {post: post.uri},
      {
        onError: () => {
          haptics.error()
          Toast.show(_(msg`Could not end the poll. Please try again.`), {
            type: 'error',
          })
        },
      },
    )
  }

  const voteCount = _(
    msg`${plural(totalVotes, {one: '# vote', other: '# votes'})}`,
  )
  const footerCopy = isClosed ? (
    <>
      {voteCount}
      {' · '}
      <Trans>Final results</Trans>
    </>
  ) : showResults ? (
    <>
      {voteCount}
      {distance ? (
        <>
          {' · '}
          <Trans>Ends in {distance}</Trans>
        </>
      ) : null}
    </>
  ) : isReadOnly ? (
    <>
      <Trans>Open the original post to vote</Trans>
      {distance ? (
        <>
          {' · '}
          <Trans>Ends in {distance}</Trans>
        </>
      ) : null}
    </>
  ) : (
    <>
      <Trans>Vote to see results</Trans>
      {distance ? (
        <>
          {' · '}
          <Trans>Ends in {distance}</Trans>
        </>
      ) : null}
    </>
  )

  return (
    <View style={[a.mt_sm, a.gap_sm, style]}>
      <PollOptionsView
        view={view}
        optionImages={optionImages}
        hasOptionImages={hasOptionImages}
        totalVotes={totalVotes}
        maxVotes={maxVotes}
        showResults={showResults}
        isClosed={isClosed}
        canVote={canVote}
        isVotePending={voteMutation.isPending}
        onVote={onVote}
        onImageError={markImageFailed}
      />

      <View style={[a.flex_row, a.align_center, a.justify_between, a.gap_sm]}>
        <Text
          style={[
            a.text_sm,
            t.atoms.text_contrast_medium,
            {lineHeight: 16, flexShrink: 1},
          ]}>
          {footerCopy}
        </Text>
        {canEnd ? (
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={_(msg`End poll`)}
            accessibilityHint={_(msg`Closes the poll for everyone`)}
            hitSlop={8}
            onPress={onEndPoll}
            style={[a.py_2xs]}>
            <Text style={[a.text_sm, {color: t.palette.primary_500}]}>
              <Trans>End poll</Trans>
            </Text>
          </Pressable>
        ) : null}
      </View>

      <Prompt.Basic
        control={endPromptControl}
        title={_(msg`End this poll?`)}
        description={_(
          msg`No one will be able to vote after the poll ends. This cannot be undone.`,
        )}
        onConfirm={confirmEndPoll}
        confirmButtonCta={_(msg`End poll`)}
        confirmButtonColor="negative"
      />
    </View>
  )
}
