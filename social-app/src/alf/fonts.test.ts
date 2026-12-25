import {afterEach, beforeEach, describe, expect, it, jest} from '@jest/globals'

import {
  clearCustomFont,
  CUSTOM_FONT_FAMILY,
  loadSavedCustomFont,
  MAX_CUSTOM_FONT_BYTES,
  saveCustomFont,
} from '#/alf/customFont.web'
import {applyFonts, type MutableTextStyle} from '#/alf/fonts'

const mockStore = new Map<string, unknown>()

jest.mock('#/env', () => ({
  IS_ANDROID: false,
  IS_WEB: true,
}))

jest.mock('idb-keyval', () => ({
  createStore: () => ({}),
  get: jest.fn((key: string) => Promise.resolve(mockStore.get(key))),
  set: jest.fn((key: string, value: unknown) => {
    mockStore.set(key, value)
    return Promise.resolve()
  }),
  del: jest.fn((key: string) => {
    mockStore.delete(key)
    return Promise.resolve()
  }),
}))

type MockFontFace = {
  family: string
  data: ArrayBuffer
  load: () => Promise<MockFontFace>
}

describe('applyFonts', () => {
  it('applies InterVariable with fallbacks for theme font', () => {
    const style: MutableTextStyle = {}
    applyFonts(style, 'theme')
    expect(style.fontFamily).toContain('InterVariable')
    expect(style.fontFamily).not.toContain(CUSTOM_FONT_FAMILY)
  })

  it('applies system fallback families without custom font for system', () => {
    const style: MutableTextStyle = {}
    applyFonts(style, 'system')
    expect(style.fontFamily).toContain('system-ui')
    expect(style.fontFamily).not.toContain(CUSTOM_FONT_FAMILY)
  })

  it('prepends OpenCampusCustomFont for customFont without DOM side effects', () => {
    const style: MutableTextStyle = {}
    applyFonts(style, 'customFont')
    expect(style.fontFamily).toMatch(
      new RegExp(`^${CUSTOM_FONT_FAMILY}, system-ui`),
    )
  })
})

describe('customFont.web', () => {
  const originalFontFace = globalThis.FontFace
  const originalDocument = globalThis.document
  let addedFaces: Set<MockFontFace>
  let shouldLoadFail = false

  beforeEach(() => {
    mockStore.clear()
    addedFaces = new Set()
    shouldLoadFail = false

    globalThis.FontFace = class {
      family: string
      data: ArrayBuffer
      constructor(family: string, data: ArrayBuffer) {
        this.family = family
        this.data = data
      }
      load() {
        if (shouldLoadFail) {
          return Promise.reject(new Error('Invalid font binary'))
        }
        return Promise.resolve(this)
      }
    } as unknown as typeof FontFace

    Object.defineProperty(globalThis, 'document', {
      configurable: true,
      value: {
        fonts: {
          add: jest.fn((face: MockFontFace) => addedFaces.add(face)),
          delete: jest.fn((face: MockFontFace) => addedFaces.delete(face)),
        },
      },
    })
  })

  afterEach(async () => {
    await clearCustomFont()
    globalThis.FontFace = originalFontFace
    Object.defineProperty(globalThis, 'document', {
      configurable: true,
      value: originalDocument,
    })
  })

  it('rejects empty or oversized font buffers without persisting', async () => {
    await expect(
      saveCustomFont({name: 'empty.woff2', size: 0, data: new ArrayBuffer(0)}),
    ).rejects.toThrow('Invalid font file size')

    await expect(
      saveCustomFont({
        name: 'huge.woff2',
        size: MAX_CUSTOM_FONT_BYTES + 1,
        data: new ArrayBuffer(MAX_CUSTOM_FONT_BYTES + 1),
      }),
    ).rejects.toThrow('Invalid font file size')

    expect(mockStore.size).toBe(0)
    expect(addedFaces.size).toBe(0)
  })

  it('rejects invalid font binaries before writing to IndexedDB', async () => {
    shouldLoadFail = true
    await expect(
      saveCustomFont({
        name: 'corrupt.woff2',
        size: 8,
        data: new ArrayBuffer(8),
      }),
    ).rejects.toThrow('Invalid font binary')

    expect(mockStore.size).toBe(0)
    expect(addedFaces.size).toBe(0)
  })

  it('saves, replaces, restores, and clears custom fonts', async () => {
    const first = await saveCustomFont({
      name: 'first.woff2',
      size: 16,
      data: new ArrayBuffer(16),
    })
    expect(first).toEqual({name: 'first.woff2', size: 16})
    expect(addedFaces.size).toBe(1)

    const second = await saveCustomFont({
      name: 'second.ttf',
      size: 32,
      data: new ArrayBuffer(32),
    })
    expect(second).toEqual({name: 'second.ttf', size: 32})
    expect(addedFaces.size).toBe(1)
    expect(document.fonts.delete).toHaveBeenCalledTimes(1)

    const restored = await loadSavedCustomFont()
    expect(restored).toEqual({name: 'second.ttf', size: 32})
    expect(addedFaces.size).toBe(1)

    await clearCustomFont()
    expect(addedFaces.size).toBe(0)
    expect(mockStore.size).toBe(0)
    expect(await loadSavedCustomFont()).toBeNull()
  })

  it('returns null on loadSavedCustomFont if stored font fails to load', async () => {
    mockStore.set('custom', {
      name: 'bad.woff2',
      size: 12,
      data: new ArrayBuffer(12),
    })
    shouldLoadFail = true
    expect(await loadSavedCustomFont()).toBeNull()
    expect(addedFaces.size).toBe(0)
  })
})
