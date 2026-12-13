import {describe, expect, it} from '@jest/globals'
import {setupI18n} from '@lingui/core'

import {
  extractShadowHintFromProfile,
  getLegacyPlatformLabel,
  getMirrorPlatform,
  hasSyncedLabel,
  isExternalMirrorAccount,
  SYNCED_LABEL,
} from '#/features/shared/externalMirror'
import {type com} from '#/lexicons'

function makeLabel(val: string): com.atproto.label.defs.Label {
  return {
    src: 'did:plc:labeler',
    uri: 'did:plc:shadow',
    val,
    cts: '2026-12-03T00:00:00.000Z',
  }
}

describe('externalMirror', () => {
  describe('getMirrorPlatform & isExternalMirrorAccount', () => {
    it('detects mirror-dlxy and mirror-xym labels', () => {
      expect(
        getMirrorPlatform({
          handle: 'alice.campus',
          labels: [makeLabel('mirror-dlxy')],
        }),
      ).toBe('dlxy')
      expect(
        getMirrorPlatform({
          handle: 'alice.campus',
          labels: [makeLabel('mirror-xym')],
        }),
      ).toBe('xym')
      expect(
        isExternalMirrorAccount({
          handle: 'alice.campus',
          labels: [makeLabel('mirror-dlxy')],
        }),
      ).toBe(true)
    })

    it('detects shadow and anon handles and anon-mirror label', () => {
      expect(getMirrorPlatform({handle: 'u12345.dlxy.campus.local'})).toBe(
        'dlxy',
      )
      expect(getMirrorPlatform({handle: 'anon-abc.xym.campus.local'})).toBe(
        'xym',
      )
      expect(
        getMirrorPlatform({
          handle: 'other.campus',
          labels: [makeLabel('anon-mirror')],
        }),
      ).toBe('external')
    })

    it('returns null once an account has migrated labels or is local', () => {
      expect(
        getMirrorPlatform({
          handle: 'u12345.dlxy.campus.local',
          labels: [makeLabel('mirror-dlxy'), makeLabel('migrated-dlxy')],
        }),
      ).toBeNull()
      expect(
        getMirrorPlatform({
          handle: 'u12345.xym.campus.local',
          labels: [makeLabel('migrated-xym')],
        }),
      ).toBeNull()
      expect(getMirrorPlatform({handle: 'bob.campus.local'})).toBeNull()
      expect(isExternalMirrorAccount(null)).toBe(false)
    })
  })

  describe('extractShadowHintFromProfile', () => {
    it('extracts platform and externalUid for unclaimed u<id> handles', () => {
      expect(
        extractShadowHintFromProfile({
          did: 'did:plc:shadow1',
          handle: 'u42.dlxy.campus.local',
          displayName: 'Alice',
          labels: [makeLabel('mirror-dlxy')],
        }),
      ).toEqual({
        platform: 'dlxy',
        externalUid: '42',
        shadowDid: 'did:plc:shadow1',
        displayName: 'Alice',
      })
    })

    it('returns null for anon handles, migrated profiles, or local accounts', () => {
      expect(
        extractShadowHintFromProfile({
          did: 'did:plc:anon',
          handle: 'anon-1.xym.campus.local',
          labels: [makeLabel('mirror-xym')],
        }),
      ).toBeNull()
      expect(
        extractShadowHintFromProfile({
          did: 'did:plc:migrated',
          handle: 'u42.dlxy.campus.local',
          labels: [makeLabel('migrated-dlxy')],
        }),
      ).toBeNull()
      expect(extractShadowHintFromProfile(undefined)).toBeNull()
    })
  })

  describe('hasSyncedLabel', () => {
    it('checks for the synced label on post objects', () => {
      expect(hasSyncedLabel({labels: [makeLabel(SYNCED_LABEL)]})).toBe(true)
      expect(hasSyncedLabel({labels: []})).toBe(false)
      expect(hasSyncedLabel({})).toBe(false)
    })
  })

  describe('getLegacyPlatformLabel', () => {
    it('maps dlxy and xym with or without i18n', () => {
      const i18n = setupI18n({locale: 'en', messages: {en: {}}})
      expect(getLegacyPlatformLabel(i18n, 'dlxy')).toBe('Dora Campus')
      expect(getLegacyPlatformLabel(i18n, 'xym')).toBe('Campus Meow')
      expect(getLegacyPlatformLabel(undefined, 'dlxy')).toBe('Dora Campus')
      expect(getLegacyPlatformLabel(undefined, 'xym')).toBe('Campus Meow')
    })
  })
})
