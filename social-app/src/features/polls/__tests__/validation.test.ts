import {type ComposerImage} from '#/state/gallery'
import {isPollValid} from '#/features/polls/validation'

const sampleImage: ComposerImage = {
  alt: '',
  source: {
    id: 'img-1',
    path: 'file:///tmp/photo.heic',
    width: 1000,
    height: 1000,
    mime: 'image/heic',
  },
}

describe('isPollValid', () => {
  it('requires 2-4 non-empty unique options', () => {
    expect(isPollValid({options: [{text: 'A'}], durationSeconds: 3600})).toBe(
      false,
    )
    expect(
      isPollValid({options: [{text: ''}, {text: 'B'}], durationSeconds: 3600}),
    ).toBe(false)
    expect(
      isPollValid({options: [{text: 'A'}, {text: 'A'}], durationSeconds: 3600}),
    ).toBe(false)
    expect(
      isPollValid({options: [{text: 'A'}, {text: 'B'}], durationSeconds: 3600}),
    ).toBe(true)
    expect(
      isPollValid({
        options: [{text: 'A'}, {text: 'B'}, {text: 'C'}, {text: 'D'}],
        durationSeconds: 3600,
      }),
    ).toBe(true)
    expect(
      isPollValid({
        options: [
          {text: 'A'},
          {text: 'B'},
          {text: 'C'},
          {text: 'D'},
          {text: 'E'},
        ],
        durationSeconds: 3600,
      }),
    ).toBe(false)
  })

  it('requires option text even when an option image is attached', () => {
    expect(
      isPollValid({
        options: [{text: '', image: sampleImage}, {text: 'B'}],
        durationSeconds: 3600,
      }),
    ).toBe(false)
    expect(
      isPollValid({
        options: [{text: '   ', image: sampleImage}, {text: 'B'}],
        durationSeconds: 3600,
      }),
    ).toBe(false)
  })

  it('accepts options with images when option text is valid', () => {
    expect(
      isPollValid({
        options: [{text: 'A', image: sampleImage}, {text: 'B'}],
        durationSeconds: 3600,
      }),
    ).toBe(true)
  })

  it('limits each option to 25 characters', () => {
    expect(
      isPollValid({
        options: [{text: 'a'.repeat(25)}, {text: 'B'}],
        durationSeconds: 3600,
      }),
    ).toBe(true)
    expect(
      isPollValid({
        options: [{text: 'a'.repeat(26)}, {text: 'B'}],
        durationSeconds: 3600,
      }),
    ).toBe(false)
  })

  it('rejects newlines in options', () => {
    expect(
      isPollValid({
        options: [{text: 'line one\nline two'}, {text: 'B'}],
        durationSeconds: 3600,
      }),
    ).toBe(false)
  })

  it('keeps the duration between 1 hour and 7 days', () => {
    expect(
      isPollValid({
        options: [{text: 'A'}, {text: 'B'}],
        durationSeconds: 3600 - 1,
      }),
    ).toBe(false)
    expect(
      isPollValid({options: [{text: 'A'}, {text: 'B'}], durationSeconds: 3600}),
    ).toBe(true)
    expect(
      isPollValid({
        options: [{text: 'A'}, {text: 'B'}],
        durationSeconds: 7 * 24 * 60 * 60,
      }),
    ).toBe(true)
    expect(
      isPollValid({
        options: [{text: 'A'}, {text: 'B'}],
        durationSeconds: 7 * 24 * 60 * 60 + 1,
      }),
    ).toBe(false)
  })
})
