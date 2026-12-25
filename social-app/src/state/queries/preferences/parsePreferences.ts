import {Client} from '@atproto/lex'
import {type BskyFeedViewPreference, type BskyPreferences} from '@bsky/sdk'
import {type LabelPreference} from '@bsky/sdk/moderation'

import {DEFAULT_LABEL_SETTINGS} from '#/state/queries/preferences/const'
import {type app} from '#/lexicons'

const LABEL_REMAP = new Map<string, string>([
  ['nsfw', 'porn'],
  ['gore', 'graphic-media'],
  ['suggestive', 'sexual'],
])

function normalizeVisibility(visibility: string): LabelPreference {
  return visibility === 'show' ? 'ignore' : (visibility as LabelPreference)
}

export function hasSavedFeedsPrefV2(
  prefs: app.bsky.actor.defs.Preferences,
): boolean {
  return prefs.some(p => p.$type === 'app.bsky.actor.defs#savedFeedsPrefV2')
}

export function parseV2ActorPreferences(
  prefs: app.bsky.actor.defs.Preferences,
): BskyPreferences {
  const adultContent = prefs.find(
    (p): p is app.bsky.actor.defs.AdultContentPref & {$type: 'app.bsky.actor.defs#adultContentPref'} =>
      p.$type === 'app.bsky.actor.defs#adultContentPref',
  )
  const personalDetails = prefs.find(
    (p): p is app.bsky.actor.defs.PersonalDetailsPref & {$type: 'app.bsky.actor.defs#personalDetailsPref'} =>
      p.$type === 'app.bsky.actor.defs#personalDetailsPref',
  )
  const declaredAge = prefs.find(
    (p): p is app.bsky.actor.defs.DeclaredAgePref & {$type: 'app.bsky.actor.defs#declaredAgePref'} =>
      p.$type === 'app.bsky.actor.defs#declaredAgePref',
  )
  const labelPrefs = prefs.filter(
    (p): p is app.bsky.actor.defs.ContentLabelPref & {$type: 'app.bsky.actor.defs#contentLabelPref'} =>
      p.$type === 'app.bsky.actor.defs#contentLabelPref',
  )
  const feedViewPrefsArr = prefs.filter(
    (p): p is app.bsky.actor.defs.FeedViewPref & {$type: 'app.bsky.actor.defs#feedViewPref'} =>
      p.$type === 'app.bsky.actor.defs#feedViewPref',
  )
  const threadView = prefs.find(
    (p): p is app.bsky.actor.defs.ThreadViewPref & {$type: 'app.bsky.actor.defs#threadViewPref'} =>
      p.$type === 'app.bsky.actor.defs#threadViewPref',
  )
  const interests = prefs.find(
    (p): p is app.bsky.actor.defs.InterestsPref & {$type: 'app.bsky.actor.defs#interestsPref'} =>
      p.$type === 'app.bsky.actor.defs#interestsPref',
  )
  const mutedWords = prefs.find(
    (p): p is app.bsky.actor.defs.MutedWordsPref & {$type: 'app.bsky.actor.defs#mutedWordsPref'} =>
      p.$type === 'app.bsky.actor.defs#mutedWordsPref',
  )
  const hiddenPosts = prefs.find(
    (p): p is app.bsky.actor.defs.HiddenPostsPref & {$type: 'app.bsky.actor.defs#hiddenPostsPref'} =>
      p.$type === 'app.bsky.actor.defs#hiddenPostsPref',
  )
  const labelersP = prefs.find(
    (p): p is app.bsky.actor.defs.LabelersPref & {$type: 'app.bsky.actor.defs#labelersPref'} =>
      p.$type === 'app.bsky.actor.defs#labelersPref',
  )
  const bskyAppState = prefs.find(
    (p): p is app.bsky.actor.defs.BskyAppStatePref & {$type: 'app.bsky.actor.defs#bskyAppStatePref'} =>
      p.$type === 'app.bsky.actor.defs#bskyAppStatePref',
  )
  const postInteraction = prefs.find(
    (p): p is app.bsky.actor.defs.PostInteractionSettingsPref & {$type: 'app.bsky.actor.defs#postInteractionSettingsPref'} =>
      p.$type === 'app.bsky.actor.defs#postInteractionSettingsPref',
  )
  const verificationP = prefs.find(
    (p): p is app.bsky.actor.defs.VerificationPrefs & {$type: 'app.bsky.actor.defs#verificationPrefs'} =>
      p.$type === 'app.bsky.actor.defs#verificationPrefs',
  )
  const liveEventP = prefs.find(
    (p): p is app.bsky.actor.defs.LiveEventPreferences & {$type: 'app.bsky.actor.defs#liveEventPreferences'} =>
      p.$type === 'app.bsky.actor.defs#liveEventPreferences',
  )
  const v2Pref = prefs.find(
    (p): p is app.bsky.actor.defs.SavedFeedsPrefV2 & {$type: 'app.bsky.actor.defs#savedFeedsPrefV2'} =>
      p.$type === 'app.bsky.actor.defs#savedFeedsPrefV2',
  )
  const v1Pref = prefs.find(
    (p): p is app.bsky.actor.defs.SavedFeedsPref & {$type: 'app.bsky.actor.defs#savedFeedsPref'} =>
      p.$type === 'app.bsky.actor.defs#savedFeedsPref',
  )

  const labels: Record<string, LabelPreference> = {...DEFAULT_LABEL_SETTINGS}
  for (const labelPref of labelPrefs) {
    if (labelPref.labelerDid) continue
    const visibility = normalizeVisibility(labelPref.visibility)
    const mappedName = LABEL_REMAP.get(labelPref.label) ?? labelPref.label
    labels[mappedName] = visibility
    if (LABEL_REMAP.has(labelPref.label)) {
      labels[labelPref.label] = visibility
    }
  }

  const feedViewPrefs: Record<string, BskyFeedViewPreference> = {}
  for (const fvp of feedViewPrefsArr) {
    const labMergeFeedEnabled = (fvp as Record<string, unknown>)
      .lab_mergeFeedEnabled
    feedViewPrefs[fvp.feed] = {
      hideReplies: fvp.hideReplies ?? false,
      hideRepliesByUnfollowed: fvp.hideRepliesByUnfollowed ?? true,
      hideRepliesByLikeCount: fvp.hideRepliesByLikeCount ?? 0,
      hideReposts: fvp.hideReposts ?? false,
      hideQuotePosts: fvp.hideQuotePosts ?? false,
      ...(typeof labMergeFeedEnabled === 'boolean' && {
        lab_mergeFeedEnabled: labMergeFeedEnabled,
      }),
    }
  }
  if (!feedViewPrefs.home) {
    feedViewPrefs.home = {
      hideReplies: false,
      hideRepliesByUnfollowed: true,
      hideRepliesByLikeCount: 0,
      hideReposts: false,
      hideQuotePosts: false,
    }
  }

  const labTreeViewEnabled = (
    threadView as Record<string, unknown> | undefined
  )?.lab_treeViewEnabled
  const threadViewPrefs = {
    sort: threadView?.sort ?? 'hotness',
    ...(typeof labTreeViewEnabled === 'boolean' && {
      lab_treeViewEnabled: labTreeViewEnabled,
    }),
  }

  const mergedLabelers = [
    ...new Set([
      ...Client.appLabelers,
      ...(labelersP?.labelers ?? []).map(l => l.did),
    ]),
  ].map(did => ({
    did,
    labels: {} as Record<string, LabelPreference>,
  }))

  for (const labelPref of labelPrefs) {
    if (!labelPref.labelerDid) continue
    const labelerEntry = mergedLabelers.find(
      l => l.did === labelPref.labelerDid,
    )
    if (labelerEntry) {
      labelerEntry.labels[labelPref.label] = normalizeVisibility(
        labelPref.visibility,
      )
    }
  }

  const mutedWordItems = (mutedWords?.items ?? []).map(word => ({
    ...word,
    actorTarget: word.actorTarget || 'all',
  }))

  const interestsUpdatedAt = (
    interests as (app.bsky.actor.defs.InterestsPref & {
      updatedAt?: BskyPreferences['interests']['updatedAt']
    }) | undefined
  )?.updatedAt

  return {
    feeds: {
      saved: v1Pref?.saved,
      pinned: v1Pref?.pinned,
    },
    savedFeeds: v2Pref?.items ?? [],
    feedViewPrefs,
    threadViewPrefs,
    moderationPrefs: {
      adultContentEnabled: adultContent?.enabled ?? false,
      labels,
      labelers: mergedLabelers,
      mutedWords: mutedWordItems,
      hiddenPosts: hiddenPosts?.items ?? [],
    },
    birthDate: personalDetails?.birthDate
      ? new Date(personalDetails.birthDate)
      : undefined,
    declaredAge,
    interests: {
      tags: interests?.tags ?? [],
      ...(interestsUpdatedAt !== undefined && {
        updatedAt: interestsUpdatedAt,
      }),
    },
    bskyAppState: {
      queuedNudges: bskyAppState?.queuedNudges ?? [],
      activeProgressGuide: bskyAppState?.activeProgressGuide,
      nuxs: bskyAppState?.nuxs ?? [],
      ...(bskyAppState?.isBetaUser !== undefined && {
        isBetaUser: bskyAppState.isBetaUser,
      }),
    },
    postInteractionSettings: {
      threadgateAllowRules: postInteraction?.threadgateAllowRules,
      postgateEmbeddingRules: postInteraction?.postgateEmbeddingRules,
    },
    verificationPrefs: verificationP ?? {hideBadges: false},
    liveEventPreferences: {
      hiddenFeedIds: liveEventP?.hiddenFeedIds ?? [],
      hideAllFeeds: liveEventP?.hideAllFeeds ?? false,
    },
  }
}
