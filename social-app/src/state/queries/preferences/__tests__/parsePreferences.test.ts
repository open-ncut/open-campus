import {Client} from '@atproto/lex'
import {getPreferences} from '@bsky/sdk'

import {
  hasSavedFeedsPrefV2,
  parseV2ActorPreferences,
} from '#/state/queries/preferences/parsePreferences'
import {type app} from '#/lexicons'

function makeMockClient(preferences: app.bsky.actor.defs.Preferences): Client {
  return {
    call: jest.fn().mockResolvedValue({preferences}),
  } as unknown as Client
}

describe('parseV2ActorPreferences parity with @bsky/sdk getPreferences', () => {
  const origAppLabelers = [...Client.appLabelers]

  afterEach(() => {
    Client.appLabelers = [...origAppLabelers]
  })

  it('detects savedFeedsPrefV2 presence accurately', () => {
    expect(hasSavedFeedsPrefV2([])).toBe(false)
    expect(
      hasSavedFeedsPrefV2([
        {
          $type: 'app.bsky.actor.defs#savedFeedsPref',
          pinned: [],
          saved: [],
        },
      ]),
    ).toBe(false)
    expect(
      hasSavedFeedsPrefV2([
        {
          $type: 'app.bsky.actor.defs#savedFeedsPrefV2',
          items: [],
        },
      ]),
    ).toBe(true)
  })

  it('matches @bsky/sdk getPreferences on a rich V2 fixture', async () => {
    Client.appLabelers = ['did:plc:app-labeler-1']

    const fixture = [
      {
        $type: 'app.bsky.actor.defs#adultContentPref',
        enabled: true,
      },
      {
        $type: 'app.bsky.actor.defs#personalDetailsPref',
        birthDate: '1999-05-15T00:00:00.000Z',
      },
      {
        $type: 'app.bsky.actor.defs#declaredAgePref',
        isOverAge13: true,
        isOverAge16: true,
        isOverAge18: true,
      },
      {
        $type: 'app.bsky.actor.defs#contentLabelPref',
        label: 'nsfw',
        visibility: 'show',
      },
      {
        $type: 'app.bsky.actor.defs#contentLabelPref',
        label: 'gore',
        visibility: 'hide',
      },
      {
        $type: 'app.bsky.actor.defs#contentLabelPref',
        label: 'suggestive',
        visibility: 'warn',
      },
      {
        $type: 'app.bsky.actor.defs#contentLabelPref',
        label: 'custom-global',
        visibility: 'show',
      },
      {
        $type: 'app.bsky.actor.defs#contentLabelPref',
        label: 'spoiler',
        labelerDid: 'did:plc:user-labeler-1',
        visibility: 'show',
      },
      {
        $type: 'app.bsky.actor.defs#contentLabelPref',
        label: 'spam',
        labelerDid: 'did:plc:app-labeler-1',
        visibility: 'hide',
      },
      {
        $type: 'app.bsky.actor.defs#contentLabelPref',
        label: 'ignored-unsubscribed',
        labelerDid: 'did:plc:unsubscribed',
        visibility: 'warn',
      },
      {
        $type: 'app.bsky.actor.defs#labelersPref',
        labelers: [
          {did: 'did:plc:user-labeler-1'},
          {did: 'did:plc:app-labeler-1'},
        ],
      },
      {
        $type: 'app.bsky.actor.defs#feedViewPref',
        feed: 'home',
        hideReplies: true,
        hideRepliesByUnfollowed: false,
        hideRepliesByLikeCount: 5,
        hideReposts: true,
        hideQuotePosts: false,
        lab_mergeFeedEnabled: true,
      },
      {
        $type: 'app.bsky.actor.defs#feedViewPref',
        feed: 'custom-feed',
        hideReplies: false,
      },
      {
        $type: 'app.bsky.actor.defs#threadViewPref',
        sort: 'newest',
        lab_treeViewEnabled: true,
      },
      {
        $type: 'app.bsky.actor.defs#interestsPref',
        tags: ['art', 'tech'],
        updatedAt: '2026-01-01T00:00:00.000Z',
      },
      {
        $type: 'app.bsky.actor.defs#mutedWordsPref',
        items: [
          {
            id: 'mw-1',
            value: 'spoiler',
            targets: ['content', 'tag'],
          },
          {
            id: 'mw-2',
            value: 'crypto',
            targets: ['content'],
            actorTarget: 'exclude-following',
          },
        ],
      },
      {
        $type: 'app.bsky.actor.defs#hiddenPostsPref',
        items: ['at://did:plc:abc/app.bsky.feed.post/123'],
      },
      {
        $type: 'app.bsky.actor.defs#bskyAppStatePref',
        queuedNudges: ['nudge-1'],
        activeProgressGuide: {guide: 'follow-10', guideComplete: false},
        nuxs: [{id: 'nux-1', completed: true}],
        isBetaUser: true,
      },
      {
        $type: 'app.bsky.actor.defs#postInteractionSettingsPref',
        threadgateAllowRules: [
          {$type: 'app.bsky.feed.threadgate#followingRule'},
        ],
        postgateEmbeddingRules: [
          {$type: 'app.bsky.feed.postgate#disableRule'},
        ],
      },
      {
        $type: 'app.bsky.actor.defs#verificationPrefs',
        hideBadges: true,
      },
      {
        $type: 'app.bsky.actor.defs#liveEventPreferences',
        hiddenFeedIds: ['feed-a'],
        hideAllFeeds: true,
      },
      {
        $type: 'app.bsky.actor.defs#savedFeedsPref',
        pinned: ['at://did:plc:abc/app.bsky.feed.generator/whats-hot'],
        saved: ['at://did:plc:abc/app.bsky.feed.generator/whats-hot'],
      },
      {
        $type: 'app.bsky.actor.defs#savedFeedsPrefV2',
        items: [
          {
            id: 'feed-1',
            type: 'timeline',
            value: 'following',
            pinned: true,
          },
          {
            id: 'feed-2',
            type: 'feed',
            value: 'at://did:plc:abc/app.bsky.feed.generator/whats-hot',
            pinned: false,
          },
        ],
      },
    ] as unknown as app.bsky.actor.defs.Preferences

    const sdkResult = await getPreferences(
      makeMockClient(fixture),
      undefined,
      {},
    )
    const localResult = parseV2ActorPreferences(fixture)

    expect(localResult).toEqual(sdkResult)
  })

  it('matches @bsky/sdk getPreferences on a minimal empty V2 fixture', async () => {
    Client.appLabelers = ['did:plc:app-labeler-default']

    const minimalFixture = [
      {
        $type: 'app.bsky.actor.defs#savedFeedsPrefV2',
        items: [],
      },
    ] as unknown as app.bsky.actor.defs.Preferences

    const sdkResult = await getPreferences(
      makeMockClient(minimalFixture),
      undefined,
      {},
    )
    const localResult = parseV2ActorPreferences(minimalFixture)

    expect(localResult).toEqual(sdkResult)
  })
})
