import {useState} from 'react'
import {View} from 'react-native'
import {getBlobCidString} from '@atproto/lex'
import {AtUri, isAtUriString} from '@atproto/syntax'
import {moderatePost, moderateProfile} from '@bsky/sdk/moderation'
import {Trans, useLingui} from '@lingui/react/macro'

import {resolveLocalAssetUrl} from '#/lib/media/localAsset'
import {createSanitizedDisplayName} from '#/lib/moderation/create-sanitized-display-name'
import {useModerationOpts} from '#/state/preferences/moderation-opts'
import {usePostQuery} from '#/state/queries/post'
import {useProfileQuery} from '#/state/queries/profile'
import {useSession} from '#/state/session'
import {atoms as a, useTheme} from '#/alf'
import {ButtonText} from '#/components/Button'
import {Image} from '#/components/images/AuthenticatedImage'
import {Link} from '#/components/Link'
import {Loader} from '#/components/Loader'
import {ContentHider} from '#/components/moderation/ContentHider'
import {PostAlerts} from '#/components/moderation/PostAlerts'
import {Text} from '#/components/Typography'
import {type tools} from '#/lexicons'
import {main as appBskyFeedPost} from '#/lexicons/app/bsky/feed/post'
import {
  main as socialOpencampusEmbedPoll,
  view as socialOpencampusEmbedPollView,
} from '#/lexicons/social/opencampus/embed/poll'
import * as bsky from '#/types/bsky'
import {canShowBskyRecordSnapshot} from './bskyRecordSnapshot'
import {BskyRecordSnapshotPreview} from './BskyRecordSnapshotPreview'
import {postCidMatch} from './postCidMatch'

type Report = Pick<
  tools.ozone.inbox.getReport.$OutputBody['report'],
  'subject' | 'record'
>

const POLL_PREVIEW_THUMB_SIZE = 32

function getPollOptionBlobCid(blob: unknown): string | undefined {
  if (!blob || typeof blob !== 'object') return undefined
  if ('ref' in blob && blob.ref && typeof blob.ref === 'object') {
    if ('$link' in blob.ref && typeof blob.ref.$link === 'string') {
      return blob.ref.$link
    }
  }
  try {
    return getBlobCidString(blob as never)
  } catch {
    return undefined
  }
}

function PollOptionPreviewRow({
  index,
  text,
  thumbUri,
}: {
  index: number
  text: string
  thumbUri?: string
}) {
  const t = useTheme()
  const [failedUri, setFailedUri] = useState<string | undefined>()
  const showImage = !!thumbUri && failedUri !== thumbUri

  if (!showImage) {
    return (
      <Text style={[a.text_sm, t.atoms.text_contrast_medium]}>• {text}</Text>
    )
  }

  return (
    <View style={[a.flex_row, a.align_center, a.gap_sm]}>
      <Image
        testID={`moderationInboxPollOptionImage-${index}`}
        source={{uri: thumbUri}}
        contentFit="cover"
        style={[
          a.rounded_xs,
          t.atoms.bg_contrast_25,
          {
            width: POLL_PREVIEW_THUMB_SIZE,
            height: POLL_PREVIEW_THUMB_SIZE,
            flexShrink: 0,
          },
        ]}
        accessible
        accessibilityLabel={text}
        accessibilityHint=""
        accessibilityIgnoresInvertColors
        onError={() => setFailedUri(thumbUri)}
      />
      <Text emoji style={[a.text_sm, t.atoms.text_contrast_medium, a.flex_1]}>
        {text}
      </Text>
    </View>
  )
}

export function PostSubjectPreview({
  report,
  enforcement,
  uri,
  subjectLabel,
  allowOwnRecordSnapshot = false,
  allowReportRecordSnapshot = false,
}: {
  report: Report
  enforcement?: tools.ozone.inbox.defs.EnforcementView
  uri: AtUri
  subjectLabel: string
  allowOwnRecordSnapshot?: boolean
  allowReportRecordSnapshot?: boolean
}) {
  const t = useTheme()
  const {i18n, t: l} = useLingui()
  const moderationOpts = useModerationOpts()
  const {currentAccount, hasSession} = useSession()
  const postQuery = usePostQuery(uri.toString())
  const cidMatch =
    postQuery.data &&
    'cid' in report.subject &&
    postCidMatch(postQuery.data, report.subject.cid)
  const post = cidMatch ? postQuery.data : undefined
  // A blob match identifies the current media, not the original post text.
  const record =
    cidMatch === 'embed' &&
    post &&
    bsky.matches(appBskyFeedPost, post.record, {strict: false})
      ? post.record
      : bsky.matches(appBskyFeedPost, report.record)
        ? report.record
        : post && bsky.matches(appBskyFeedPost, post.record, {strict: false})
          ? post.record
          : undefined
  /*
   * Ozone can return the owner's removed record even when AppView cannot.
   * Reported records use the separate text-only fallback below.
   */
  const canUseSnapshot =
    allowOwnRecordSnapshot &&
    hasSession &&
    uri.host === currentAccount?.did &&
    bsky.matches(appBskyFeedPost, report.record)
  const poll =
    record && bsky.isType(socialOpencampusEmbedPoll, record.embed)
      ? record.embed
      : undefined
  const pollView =
    post && bsky.isType(socialOpencampusEmbedPollView, post.embed)
      ? post.embed
      : undefined
  const parentUri =
    record?.reply && isAtUriString(record.reply.parent.uri, {strict: false})
      ? new AtUri(record.reply.parent.uri)
      : undefined
  const {data: parentProfile} = useProfileQuery({did: parentUri?.host})
  const parentName =
    parentProfile && moderationOpts
      ? createSanitizedDisplayName(
          parentProfile,
          false,
          moderateProfile(parentProfile, moderationOpts).ui('displayName'),
        )
      : undefined
  const moderation =
    post && moderationOpts ? moderatePost(post, moderationOpts) : undefined
  const canOpenPost =
    post &&
    moderation &&
    postQuery.isSuccess &&
    enforcement?.state !== 'removed' &&
    enforcement?.state !== 'takendown'
  const title =
    post && moderation && record?.reply
      ? parentName
        ? l`Reply to ${parentName}`
        : l`Reply`
      : subjectLabel
  const isLoading = postQuery.isPending || (!!post && !moderationOpts)
  const text = record?.text ? (
    <Text emoji numberOfLines={2} style={[a.text_md]}>
      <Trans>“{record.text}”</Trans>
    </Text>
  ) : null
  const pollOptions = poll ? (
    <View style={[a.gap_xs]}>
      {poll.options.map((option, index) => {
        const viewThumb = resolveLocalAssetUrl(
          pollView?.options[index]?.image?.thumb,
        )
        const recordCid = getPollOptionBlobCid(option.image?.image)
        const recordThumb = recordCid
          ? resolveLocalAssetUrl(`cid:${recordCid}`)
          : undefined
        const thumbUri = viewThumb ?? recordThumb

        return (
          <PollOptionPreviewRow
            key={index}
            index={index}
            text={option.text}
            thumbUri={thumbUri}
          />
        )
      })}
    </View>
  ) : null

  if (
    allowReportRecordSnapshot &&
    !isLoading &&
    !post &&
    canShowBskyRecordSnapshot(uri, report)
  ) {
    return (
      <BskyRecordSnapshotPreview
        report={report}
        uri={uri}
        subjectLabel={subjectLabel}
        liveLabels={postQuery.data?.labels}
        liveCid={
          postQuery.data?.uri === uri.toString()
            ? postQuery.data.cid
            : undefined
        }
      />
    )
  }

  return (
    <View testID="moderationInboxPostPreview" style={[a.gap_sm]}>
      <Text emoji style={[a.text_md, a.font_semi_bold]}>
        {title}
      </Text>
      {isLoading ? (
        <Loader size="md" />
      ) : record && ((post && moderation) || canUseSnapshot) ? (
        <>
          {post && moderation ? (
            <ContentHider modui={moderation.ui('contentView')}>
              <PostAlerts
                post={post}
                modui={moderation.ui('contentView')}
                style={[a.pb_xs]}
              />
              {text}
              {pollOptions}
            </ContentHider>
          ) : (
            <>
              {text}
              {pollOptions}
            </>
          )}
          {cidMatch === 'embed' ? (
            <Text style={[a.text_sm, t.atoms.text_contrast_medium]}>
              <Trans>Current version of post</Trans>
            </Text>
          ) : null}
          <Text style={[a.text_sm, t.atoms.text_contrast_medium]}>
            <Trans>
              Posted{' '}
              {i18n.date(new Date(record.createdAt), {dateStyle: 'medium'})}
            </Trans>
          </Text>
          {canOpenPost ? (
            <View style={[a.align_start]}>
              <Link
                testID="moderationInboxOpenPost"
                to={{
                  screen: 'PostThread',
                  params: {name: uri.host, rkey: uri.rkey},
                }}
                label={l`Open post`}
                size="tiny"
                color="secondary">
                <ButtonText>
                  <Trans>Open post</Trans>
                </ButtonText>
              </Link>
            </View>
          ) : null}
        </>
      ) : (
        <>
          <Text style={[a.text_md]}>
            <Trans>Post unavailable</Trans>
          </Text>
          {record ? (
            <Text style={[a.text_sm, t.atoms.text_contrast_medium]}>
              <Trans>
                Posted{' '}
                {i18n.date(new Date(record.createdAt), {dateStyle: 'medium'})}
              </Trans>
            </Text>
          ) : null}
        </>
      )}
    </View>
  )
}
