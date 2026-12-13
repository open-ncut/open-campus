import {describe, expect, it} from '@jest/globals'

import {resolveOpenCampusClosed} from '#/env/openCampusClosed'

describe('resolveOpenCampusClosed', () => {
  it('defaults to enabled unless explicitly false or 0 in dev', () => {
    expect(resolveOpenCampusClosed({})).toBe(true)
    expect(resolveOpenCampusClosed({envValue: undefined})).toBe(true)
    expect(resolveOpenCampusClosed({envValue: ''})).toBe(true)
    expect(resolveOpenCampusClosed({envValue: 'true'})).toBe(true)
    expect(resolveOpenCampusClosed({envValue: '1'})).toBe(true)
    expect(resolveOpenCampusClosed({envValue: 'false'})).toBe(false)
    expect(resolveOpenCampusClosed({envValue: '0'})).toBe(false)
  })

  it('locks release builds to true or throws when strict', () => {
    expect(
      resolveOpenCampusClosed({envValue: 'false', isReleaseBuild: true}),
    ).toBe(true)
    expect(
      resolveOpenCampusClosed({envValue: '0', isReleaseBuild: true}),
    ).toBe(true)
    expect(() =>
      resolveOpenCampusClosed({
        envValue: 'false',
        isReleaseBuild: true,
        strict: true,
      }),
    ).toThrow(
      'EXPO_PUBLIC_OPEN_CAMPUS_CLOSED cannot be disabled in release/production builds',
    )
    expect(
      resolveOpenCampusClosed({
        envValue: 'true',
        isReleaseBuild: true,
        strict: true,
      }),
    ).toBe(true)
  })
})
