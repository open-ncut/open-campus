import {type ComposerImage} from '#/state/gallery'
import {composerReducer, createComposerState} from './composer'

jest.mock('#/state/gallery', () => ({
  createInitialImages: jest.fn(),
}))
jest.mock('#/logger', () => ({
  logger: {
    warn: jest.fn(),
  },
}))
jest.mock('#/state/queries/postgate/util', () => ({
  createPostgateRecord: jest.fn(() => ({})),
}))
jest.mock('#/state/queries/threadgate', () => ({
  threadgateRecordToAllowUISetting: jest.fn(() => []),
}))

function createState() {
  return createComposerState({
    initText: undefined,
    initMention: undefined,
    initImageUris: undefined,
    initQuoteUri: undefined,
    initInteractionSettings: undefined,
  })
}

describe('composerReducer', () => {
  describe('add_post', () => {
    it('selects the appended post and requests focus', () => {
      const state = createState()

      const nextState = composerReducer(state, {type: 'add_post'})

      expect(nextState.thread.posts).toHaveLength(2)
      expect(nextState.activePostIndex).toBe(1)
      expect(nextState.mutableNeedsFocusActive).toBe(true)
    })

    it('selects a post inserted in the middle of a thread', () => {
      let state = createState()
      state = composerReducer(state, {type: 'add_post'})
      state = composerReducer(state, {type: 'add_post'})

      const lastPostId = state.thread.posts[2].id
      state = composerReducer(state, {
        type: 'focus_post',
        postId: state.thread.posts[0].id,
      })

      const nextState = composerReducer(state, {type: 'add_post'})

      expect(nextState.thread.posts).toHaveLength(4)
      expect(nextState.activePostIndex).toBe(1)
      expect(nextState.thread.posts[2].id).not.toBe(lastPostId)
      expect(nextState.thread.posts[3].id).toBe(lastPostId)
      expect(nextState.mutableNeedsFocusActive).toBe(true)
    })
  })
})

describe('createComposerState', () => {
  const quoteUri = 'at://did:plc:alice/app.bsky.feed.post/3kquote'

  it('quotes the post at initQuoteUri', () => {
    const state = createComposerState({
      initText: undefined,
      initMention: undefined,
      initImageUris: undefined,
      initQuoteUri: quoteUri,
      initInteractionSettings: undefined,
    })

    expect(state.thread.posts[0].embed.quote).toEqual({
      type: 'link',
      uri: 'https://bsky.app/profile/did:plc:alice/post/3kquote',
    })
  })

  it('prefers initQuoteUri over a post link in initText', () => {
    const state = createComposerState({
      initText: 'look https://bsky.app/profile/bob.test/post/3kother',
      initMention: undefined,
      initImageUris: undefined,
      initQuoteUri: quoteUri,
      initInteractionSettings: undefined,
    })

    expect(state.thread.posts[0].embed.quote?.uri).toBe(
      'https://bsky.app/profile/did:plc:alice/post/3kquote',
    )
  })
})

describe('poll embeds', () => {
  const sampleImage: ComposerImage = {
    alt: '',
    source: {
      id: 'img-1',
      path: 'file:///tmp/option-a.png',
      width: 1200,
      height: 900,
      mime: 'image/png',
    },
  }

  it('clears other embeds when a poll is added', () => {
    let state = createState()
    const postId = state.thread.posts[0].id
    state = composerReducer(state, {
      type: 'update_post',
      postId,
      postAction: {
        type: 'embed_add_uri',
        uri: 'https://example.com',
      },
    })

    state = composerReducer(state, {
      type: 'update_post',
      postId,
      postAction: {
        type: 'embed_update_poll',
        poll: {
          options: [{text: 'A'}, {text: 'B'}],
          durationSeconds: 86400,
        },
      },
    })

    expect(state.thread.posts[0].embed.poll).toEqual({
      options: [{text: 'A'}, {text: 'B'}],
      durationSeconds: 86400,
    })
    expect(state.thread.posts[0].embed.link).toBeUndefined()
    expect(state.thread.posts[0].embed.quote).toBeUndefined()
    expect(state.thread.posts[0].embed.media).toBeUndefined()
  })

  it('saves poll option images and still clears other embeds', () => {
    let state = createState()
    const postId = state.thread.posts[0].id
    state = composerReducer(state, {
      type: 'update_post',
      postId,
      postAction: {
        type: 'embed_add_images',
        images: [sampleImage],
      },
    })

    state = composerReducer(state, {
      type: 'update_post',
      postId,
      postAction: {
        type: 'embed_update_poll',
        poll: {
          options: [{text: 'A', image: sampleImage}, {text: 'B'}],
          durationSeconds: 86400,
        },
      },
    })

    expect(state.thread.posts[0].embed.poll).toEqual({
      options: [{text: 'A', image: sampleImage}, {text: 'B'}],
      durationSeconds: 86400,
    })
    expect(state.thread.posts[0].embed.media).toBeUndefined()
    expect(state.thread.posts[0].embed.link).toBeUndefined()
    expect(state.thread.posts[0].embed.quote).toBeUndefined()
  })

  it('keeps a poll when another embed is attempted', () => {
    let state = createState()
    const postId = state.thread.posts[0].id
    state = composerReducer(state, {
      type: 'update_post',
      postId,
      postAction: {
        type: 'embed_update_poll',
        poll: {
          options: [{text: 'A', image: sampleImage}, {text: 'B'}],
          durationSeconds: 3600,
        },
      },
    })

    state = composerReducer(state, {
      type: 'update_post',
      postId,
      postAction: {
        type: 'embed_add_uri',
        uri: 'https://example.com',
      },
    })

    state = composerReducer(state, {
      type: 'update_post',
      postId,
      postAction: {
        type: 'embed_add_images',
        images: [sampleImage],
      },
    })

    expect(state.thread.posts[0].embed.poll).toEqual({
      options: [{text: 'A', image: sampleImage}, {text: 'B'}],
      durationSeconds: 3600,
    })
    expect(state.thread.posts[0].embed.link).toBeUndefined()
    expect(state.thread.posts[0].embed.media).toBeUndefined()
  })
})
