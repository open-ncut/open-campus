import {type AtUri, isValidDid} from '@atproto/syntax'

import {type tools} from '#/lexicons'
import {
  $type as appBskyActorStatusType,
  live as appBskyActorStatusLive,
  main as appBskyActorStatus,
} from '#/lexicons/app/bsky/actor/status'
import {
  $type as appBskyFeedGeneratorType,
  main as appBskyFeedGenerator,
} from '#/lexicons/app/bsky/feed/generator'
import {
  $type as appBskyFeedPostType,
  main as appBskyFeedPost,
} from '#/lexicons/app/bsky/feed/post'
import {
  $type as appBskyGraphListType,
  main as appBskyGraphList,
} from '#/lexicons/app/bsky/graph/list'
import {
  $type as appBskyGraphStarterpackType,
  main as appBskyGraphStarterpack,
} from '#/lexicons/app/bsky/graph/starterpack'
import {
  selfLabels as comAtprotoLabelDefsSelfLabels,
} from '#/lexicons/com/atproto/label/defs'
import {
  main as comAtprotoRepoStrongRef,
} from '#/lexicons/com/atproto/repo/strongRef'
import * as bsky from '#/types/bsky'

export function canShowBskyRecordSnapshot(
  uri: AtUri,
  report: Pick<tools.ozone.inbox.getReport.ReportView, 'subject' | 'record'>,
) {
  return (
    isValidDid(uri.host) &&
    bsky.matches(comAtprotoRepoStrongRef, report.subject) &&
    !!getBskyRecordSnapshot(uri.collection, report.record)
  )
}

/** Text fields from supported record types returned by the moderation service. */
export function getBskyRecordSnapshot(collection: string, record: unknown) {
  if (
    collection === appBskyFeedPostType &&
    bsky.matches(appBskyFeedPost, record) &&
    record.text
  ) {
    return {
      kind: 'post' as const,
      text: record.text,
      facets: record.facets,
      tags: record.tags,
      langs: record.langs,
      createdAt: record.createdAt,
      labels: selfLabels(record.labels),
    }
  }
  if (
    collection === appBskyFeedGeneratorType &&
    bsky.matches(appBskyFeedGenerator, record)
  ) {
    return {
      kind: 'feed' as const,
      name: record.displayName,
      description: record.description,
      createdAt: record.createdAt,
      labels: selfLabels(record.labels),
    }
  }
  if (
    collection === appBskyGraphListType &&
    bsky.matches(appBskyGraphList, record)
  ) {
    return {
      kind: 'list' as const,
      name: record.name,
      description: record.description,
      createdAt: record.createdAt,
      labels: selfLabels(record.labels),
    }
  }
  if (
    collection === appBskyGraphStarterpackType &&
    bsky.matches(appBskyGraphStarterpack, record)
  ) {
    return {
      kind: 'starterPack' as const,
      name: record.name,
      description: record.description,
      createdAt: record.createdAt,
      labels: undefined,
    }
  }
  if (
    collection === appBskyActorStatusType &&
    bsky.matches(appBskyActorStatus, record) &&
    record.status === appBskyActorStatusLive.value
  ) {
    return {
      kind: 'liveStatus' as const,
      createdAt: record.createdAt,
      labels: undefined,
    }
  }
}

function selfLabels(labels: unknown) {
  return bsky.matches(comAtprotoLabelDefsSelfLabels, labels)
    ? labels.values
    : undefined
}
