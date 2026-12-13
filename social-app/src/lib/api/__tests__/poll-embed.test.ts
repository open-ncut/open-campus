import {type Client} from '@atproto/lex'
import {RichText} from '@bsky/sdk/richtext'
import {beforeAll, beforeEach, describe, expect, it, jest} from '@jest/globals'
import {i18n} from '@lingui/core'
import {type QueryClient} from '@tanstack/react-query'

import {post} from '#/lib/api'
import {IMAGE_SIZE_CONFIG_POLL_OPTIONS} from '#/lib/constants'
import {type ComposerImage} from '#/state/gallery'
import {
  type PollDraft,
  type ThreadDraft,
} from '#/view/com/composer/state/composer'
import {type app} from '#/lexicons'

const mockCompressImage = jest.fn<(...args: unknown[]) => Promise<unknown>>()
const mockUploadBlob = jest.fn<(...args: unknown[]) => Promise<unknown>>()
const mockComputeCid = jest.fn<(...args: unknown[]) => Promise<string>>()

jest.mock('#/logger', () => ({
  logger: {
    debug: jest.fn(),
    error: jest.fn(),
    info: jest.fn(),
    warn: jest.fn(),
  },
}))
jest.mock('#/state/queries/resolve-link', () => ({
  fetchResolveGifQuery: jest.fn(),
  fetchResolveLinkQuery: jest.fn(),
}))
jest.mock('#/state/queries/threadgate', () => ({
  createThreadgateRecord: jest.fn(),
  threadgateAllowUISettingToAllowRecordValue: jest.fn(),
}))
jest.mock('#/state/gallery', () => ({
  compressImage: (...args: unknown[]) => mockCompressImage(...args),
}))
jest.mock('#/lib/api/upload-blob', () => ({
  uploadBlob: (...args: unknown[]) => mockUploadBlob(...args),
}))
jest.mock('#/lib/api/computeCid', () => ({
  computeCid: (...args: unknown[]) => mockComputeCid(...args),
}))

function makeThread(poll: PollDraft): ThreadDraft {
  return {
    posts: [
      {
        id: 'post-1',
        richtext: new RichText({text: 'Lunch?'}),
        labels: [],
        shortenedGraphemeLength: 6,
        embed: {
          quote: undefined,
          media: undefined,
          link: undefined,
          poll,
        },
      },
    ],
    postgate: {
      $type: 'app.bsky.feed.postgate',
      createdAt: '2026-12-04T00:00:00.000Z',
      post: '' as app.bsky.feed.postgate.Main['post'],
      embeddingRules: [],
    },
    threadgate: [{type: 'everybody'}],
  }
}

describe('post() poll embed resolution', () => {
  const sampleImage: ComposerImage = {
    alt: '',
    source: {
      id: 'img-1',
      path: 'file:///tmp/canteen.png',
      width: 2400,
      height: 1800,
      mime: 'image/png',
    },
  }

  beforeAll(() => {
    i18n.load('en', {})
    i18n.activate('en')
  })

  beforeEach(() => {
    jest.clearAllMocks()
    mockComputeCid.mockResolvedValue('bafyreitest')
  })

  it('compresses and uploads option images and builds poll record', async () => {
    const fakeBlob = {
      $type: 'blob',
      ref: {$link: 'bafkreipolloption1'},
      mimeType: 'image/jpeg',
      size: 12345,
    }
    mockCompressImage.mockResolvedValue({
      path: 'file:///cache/compressed.jpg',
      width: 1600,
      height: 1200,
      mime: 'image/jpeg',
      size: 12345,
    })
    mockUploadBlob.mockResolvedValue({blob: fakeBlob})

    const applyWritesCall = jest.fn<(...args: unknown[]) => Promise<unknown>>()
    applyWritesCall.mockResolvedValue({})
    const pdsClient = {
      assertDid: 'did:plc:alice',
      call: applyWritesCall,
    } as unknown as Client
    const onStateChange = jest.fn()

    await post({} as QueryClient, {
      thread: makeThread({
        options: [
          {text: '  Canteen 1  ', image: sampleImage},
          {text: ' Canteen 2 '},
        ],
        durationSeconds: 3600,
      }),
      onStateChange,
      appviewClient: {} as Client,
      chatClient: {} as Client,
      pdsClient,
    })

    expect(onStateChange).toHaveBeenCalledWith('Uploading poll images…')
    expect(mockCompressImage).toHaveBeenCalledTimes(1)
    expect(mockCompressImage).toHaveBeenCalledWith(
      sampleImage,
      IMAGE_SIZE_CONFIG_POLL_OPTIONS,
    )
    expect(mockUploadBlob).toHaveBeenCalledTimes(1)
    expect(mockUploadBlob).toHaveBeenCalledWith(
      pdsClient,
      'file:///cache/compressed.jpg',
      'image/jpeg',
    )

    expect(applyWritesCall).toHaveBeenCalledTimes(1)
    const applyWritesInput = applyWritesCall.mock.calls[0][1] as {
      writes: Array<{value: {embed: unknown}}>
    }
    expect(applyWritesInput.writes[0].value.embed).toEqual({
      $type: 'social.opencampus.embed.poll',
      options: [
        {
          text: 'Canteen 1',
          image: {
            image: fakeBlob,
            aspectRatio: {width: 1600, height: 1200},
          },
        },
        {
          text: 'Canteen 2',
        },
      ],
      closesAt: expect.any(String),
    })
  })

  it('keeps text-only poll options without compressing or uploading', async () => {
    const applyWritesCall = jest.fn<(...args: unknown[]) => Promise<unknown>>()
    applyWritesCall.mockResolvedValue({})
    const pdsClient = {
      assertDid: 'did:plc:alice',
      call: applyWritesCall,
    } as unknown as Client
    const onStateChange = jest.fn()

    await post({} as QueryClient, {
      thread: makeThread({
        options: [{text: 'A'}, {text: 'B'}],
        durationSeconds: 3600,
      }),
      onStateChange,
      appviewClient: {} as Client,
      chatClient: {} as Client,
      pdsClient,
    })

    expect(onStateChange).not.toHaveBeenCalledWith('Uploading poll images…')
    expect(mockCompressImage).not.toHaveBeenCalled()
    expect(mockUploadBlob).not.toHaveBeenCalled()
    const applyWritesInput = applyWritesCall.mock.calls[0][1] as {
      writes: Array<{value: {embed: unknown}}>
    }
    expect(applyWritesInput.writes[0].value.embed).toEqual({
      $type: 'social.opencampus.embed.poll',
      options: [{text: 'A'}, {text: 'B'}],
      closesAt: expect.any(String),
    })
  })

  it('fails publishing without calling applyWrites if an option image upload fails', async () => {
    mockCompressImage.mockResolvedValue({
      path: 'file:///cache/compressed.jpg',
      width: 1200,
      height: 900,
      mime: 'image/jpeg',
      size: 10000,
    })
    mockUploadBlob.mockRejectedValue(new Error('upload failed'))

    const applyWritesCall = jest.fn<(...args: unknown[]) => Promise<unknown>>()
    const pdsClient = {
      assertDid: 'did:plc:alice',
      call: applyWritesCall,
    } as unknown as Client

    await expect(
      post({} as QueryClient, {
        thread: makeThread({
          options: [{text: 'A', image: sampleImage}, {text: 'B'}],
          durationSeconds: 3600,
        }),
        appviewClient: {} as Client,
        chatClient: {} as Client,
        pdsClient,
      }),
    ).rejects.toThrow('upload failed')

    expect(applyWritesCall).not.toHaveBeenCalled()
  })
})
