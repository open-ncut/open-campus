import {describe, expect, it} from '@jest/globals'

import {
  accentPref as socialOpencampusDefsAccentPref,
} from '#/lexicons/social/opencampus/defs'
import {ACCENT_PREF_TYPE, parseAccentPref} from './accent-pref-core'

describe('accent preference', () => {
  it('matches the lexicon type', () => {
    expect(ACCENT_PREF_TYPE).toBe(socialOpencampusDefsAccentPref.$type)
  })

  it('reports missing entries', () => {
    expect(parseAccentPref(undefined)).toEqual({found: false})
    expect(parseAccentPref([])).toEqual({found: false})
  })

  it('parses a known accent', () => {
    expect(
      parseAccentPref([{$type: ACCENT_PREF_TYPE, accent: 'teal'}]),
    ).toEqual({found: true, accent: 'teal'})
  })

  it('keeps unknown values but does not apply them', () => {
    expect(
      parseAccentPref([{$type: ACCENT_PREF_TYPE, accent: '#123456'}]),
    ).toEqual({found: true})
    expect(parseAccentPref([{$type: ACCENT_PREF_TYPE}])).toEqual({
      found: true,
    })
  })

  it('ignores other preference types', () => {
    expect(
      parseAccentPref([{$type: 'app.bsky.actor.defs#other', accent: 'teal'}]),
    ).toEqual({found: false})
  })
})
