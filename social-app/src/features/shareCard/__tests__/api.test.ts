import {campusXrpcFetch} from '#/lib/campus-xrpc'
import {logger} from '#/logger'
import {
  createShareCard,
  resolveShareCard,
  trackPostView,
  trackScan,
} from '#/features/shareCard/api'

jest.mock('#/lib/campus-xrpc', () => ({
  campusXrpcFetch: jest.fn(),
}))

jest.mock('#/logger', () => ({
  logger: {
    info: jest.fn(),
  },
}))

const mockCampusXrpcFetch = campusXrpcFetch as jest.MockedFunction<
  typeof campusXrpcFetch
>
const mockLoggerInfo = logger.info as jest.MockedFunction<typeof logger.info>

const POST_URI = 'at://did:plc:alice/app.bsky.feed.post/3kabc'

describe('shareCard api', () => {
  beforeEach(() => {
    mockCampusXrpcFetch.mockReset()
    mockLoggerInfo.mockReset()
  })

  it('creates a share card with authenticated client', async () => {
    const fakeClient = {agent: {fetchHandler: jest.fn()}}
    mockCampusXrpcFetch.mockResolvedValueOnce({
      cardId: 'sc_1',
      postUri: POST_URI,
      sharePath: '/profile/alice.test/post/3kabc?share=sc_1',
      shortPath: '/s/sc_1',
    })

    const res = await createShareCard(fakeClient, POST_URI)

    expect(res).toEqual({
      cardId: 'sc_1',
      postUri: POST_URI,
      sharePath: '/profile/alice.test/post/3kabc?share=sc_1',
      shortPath: '/s/sc_1',
    })
    expect(mockCampusXrpcFetch).toHaveBeenCalledWith({
      path: '/xrpc/app.openncut.share.createCard',
      method: 'POST',
      body: {postUri: POST_URI},
      client: fakeClient,
      serviceUrl: undefined,
      requireAuth: true,
      signal: undefined,
    })
  })

  it('resolves a short card link without requiring auth', async () => {
    mockCampusXrpcFetch.mockResolvedValueOnce({
      cardId: 'sc_1',
      sharePath: '/profile/alice.test/post/3kabc?share=sc_1',
      shortPath: '/s/sc_1',
    })

    const res = await resolveShareCard('sc_1')

    expect(res.shortPath).toBe('/s/sc_1')
    expect(mockCampusXrpcFetch).toHaveBeenCalledWith({
      path: '/xrpc/app.openncut.share.resolveCard',
      params: {cardId: 'sc_1'},
      client: undefined,
      serviceUrl: undefined,
      requireAuth: false,
      signal: undefined,
    })
  })

  it('tracks scans and post views with optional auth client', async () => {
    const fakeClient = {agent: {fetchHandler: jest.fn()}}
    mockCampusXrpcFetch.mockResolvedValue({ok: true})

    await expect(
      trackScan('sc_123', {client: fakeClient}),
    ).resolves.toBeUndefined()
    expect(mockCampusXrpcFetch).toHaveBeenCalledWith({
      path: '/xrpc/app.openncut.share.trackScan',
      method: 'POST',
      body: {cardId: 'sc_123'},
      client: fakeClient,
      serviceUrl: undefined,
      requireAuth: false,
    })

    await expect(trackPostView(POST_URI)).resolves.toBeUndefined()
    expect(mockCampusXrpcFetch).toHaveBeenCalledWith({
      path: '/xrpc/app.openncut.share.trackView',
      method: 'POST',
      body: {postUri: POST_URI},
      client: undefined,
      serviceUrl: undefined,
      requireAuth: false,
    })
  })

  it('swallows tracking errors and logs safely', async () => {
    mockCampusXrpcFetch.mockRejectedValueOnce(new Error('network down'))

    await expect(trackScan('sc_123')).resolves.toBeUndefined()
    expect(mockLoggerInfo).toHaveBeenCalledWith(
      'share-card tracking failed',
      expect.objectContaining({path: '/xrpc/app.openncut.share.trackScan'}),
    )

    mockCampusXrpcFetch.mockRejectedValueOnce(new Error('500'))
    await expect(trackPostView(POST_URI)).resolves.toBeUndefined()
  })
})
