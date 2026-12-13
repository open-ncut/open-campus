import {setupI18n} from '@lingui/core'

import {campusXrpcFetch} from '#/lib/campus-xrpc'
import {
  createMigrationChallenge,
  formatSuggestedPostLabel,
  isVerificationPendingError,
  listLegacyBindings,
  searchShadows,
  updateLegacySyncMode,
  verifyAndApplyMigration,
} from '#/features/legacyMigration/api'

jest.mock('#/lib/campus-xrpc', () => ({
  campusXrpcFetch: jest.fn(),
}))

const mockCampusXrpcFetch = campusXrpcFetch as jest.MockedFunction<
  typeof campusXrpcFetch
>

describe('legacyMigration api', () => {
  beforeEach(() => {
    mockCampusXrpcFetch.mockReset()
  })

  it('searches shadows unauthenticated with optional params', async () => {
    mockCampusXrpcFetch.mockResolvedValueOnce({
      shadows: [{externalUid: '1001', platform: 'dlxy'}],
    })

    const res = await searchShadows({q: ' alice ', platform: 'dlxy', limit: 20})

    expect(res).toEqual([{externalUid: '1001', platform: 'dlxy'}])
    expect(mockCampusXrpcFetch).toHaveBeenCalledWith({
      path: '/xrpc/org.openncut.migration.searchShadow',
      params: {q: 'alice', platform: 'dlxy', limit: 20},
      serviceUrl: undefined,
      requireAuth: false,
      signal: undefined,
    })
  })

  it('lists and updates legacy bindings via session client', async () => {
    const fakeClient = {agent: {fetchHandler: jest.fn()}}
    mockCampusXrpcFetch.mockResolvedValueOnce({bindings: [{externalUid: '1'}]})

    await expect(listLegacyBindings(fakeClient)).resolves.toEqual([
      {externalUid: '1'},
    ])
    expect(mockCampusXrpcFetch).toHaveBeenCalledWith({
      path: '/xrpc/org.openncut.migration.listBindings',
      client: fakeClient,
    })

    mockCampusXrpcFetch.mockResolvedValueOnce({ok: true})
    await expect(
      updateLegacySyncMode(fakeClient, {
        platform: 'xym',
        externalUid: '2',
        syncMode: 'paused',
      }),
    ).resolves.toEqual({ok: true})
  })

  it('creates challenges and applies verification with optional client', async () => {
    mockCampusXrpcFetch.mockResolvedValueOnce({challengeId: 'ch_1'})
    await expect(
      createMigrationChallenge(
        null,
        {platform: 'dlxy', externalUid: '42', action: 'claim_upgrade'},
        'https://campus.example',
      ),
    ).resolves.toEqual({challengeId: 'ch_1'})

    mockCampusXrpcFetch.mockResolvedValueOnce({ok: true, action: 'opt_out'})
    await expect(
      verifyAndApplyMigration(null, {challengeId: 'ch_1', postId: 'p_1'}),
    ).resolves.toEqual({ok: true, action: 'opt_out'})

    mockCampusXrpcFetch.mockResolvedValueOnce({
      ok: true,
      action: 'claim_upgrade',
      did: 'did:plc:u1',
      handle: 'alice.campus.local',
    })
    await expect(
      verifyAndApplyMigration(null, {
        challengeId: 'ch_2',
        postId: 'p_2',
        handle: 'alice',
        password: 'password123',
        inviteCode: 'OC-7K9M-2P4Q-8R3T',
      }),
    ).resolves.toMatchObject({ok: true, action: 'claim_upgrade'})
    expect(mockCampusXrpcFetch).toHaveBeenLastCalledWith({
      path: '/xrpc/org.openncut.migration.verifyAndApply',
      method: 'POST',
      body: {
        challengeId: 'ch_2',
        postId: 'p_2',
        handle: 'alice',
        password: 'password123',
        inviteCode: 'OC-7K9M-2P4Q-8R3T',
      },
      client: null,
      serviceUrl: undefined,
      requireAuth: false,
    })
  })

  it('recognizes VerificationPending error objects', () => {
    expect(isVerificationPendingError({code: 'VerificationPending'})).toBe(true)
    expect(isVerificationPendingError({code: 'BadRequest'})).toBe(false)
    expect(isVerificationPendingError(null)).toBe(false)
  })

  it('formats suggested post labels via i18n', () => {
    const i18n = setupI18n({locale: 'en', messages: {en: {}}})
    const label = formatSuggestedPostLabel(i18n, {
      postId: 'p1',
      preview: 'Hello world',
      authorName: 'Alice',
      createdAt: '2026-12-01T10:30:00.000Z',
      isOwnPost: false,
    })
    expect(label).toContain('Hello world')
    expect(label).toContain('Alice')
  })
})
