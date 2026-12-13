import {parseEmbed} from './post'

describe('parseEmbed', () => {
  it('parses native poll views', () => {
    const embed = {
      $type: 'social.opencampus.embed.poll#view',
      options: [{text: 'A'}, {text: 'B'}],
      closesAt: '2026-12-04T12:00:00.000Z',
      isClosed: false,
      showResults: false,
    }

    expect(parseEmbed(embed as never)).toEqual({
      type: 'poll',
      view: embed,
    })
  })
})
