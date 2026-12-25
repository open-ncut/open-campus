import {StyleSheet, type TextStyle, type ViewStyle} from 'react-native'
import {fireEvent, screen} from '@testing-library/react-native'

import {
  basePost,
  i18n,
  I18nProvider,
  LOCAL_BLOB_A,
  LOCAL_BLOB_B,
  makePollEmbed,
  mockToastShow,
  mockVoteMutate,
  PollEmbed,
  PostEmbedViewContext,
  renderPoll,
  setMockCurrentAccount,
} from './PollEmbedTestSetup'

describe('PollEmbed', () => {
  it('renders X-style outlined pills for polls without images', () => {
    renderPoll(makePollEmbed())

    expect(screen.queryByTestId('pollImageGrid')).toBeNull()
    expect(screen.queryByTestId('pollOptionCard-0')).toBeNull()
    expect(screen.getByTestId('pollOptionList')).toBeTruthy()

    const btn0Style = StyleSheet.flatten(
      screen.getByTestId('pollOptionBtn-0').props.style,
    ) as ViewStyle
    expect(btn0Style.borderRadius).toBe(999)
    expect(btn0Style.borderWidth).toBe(1)
    expect(btn0Style.borderColor).toBe('#d4dbe4')
    expect(btn0Style.minHeight).toBe(36)
    expect(btn0Style.paddingHorizontal).toBe(16)
    expect(btn0Style.paddingVertical).toBe(8)
    expect(btn0Style.backgroundColor).toBeUndefined()

    const labelStyle = StyleSheet.flatten(
      screen.getByText('Canteen 1').props.style,
    ) as TextStyle
    expect(labelStyle.color).toBe('#1083fe')
    expect(labelStyle.fontWeight).toBe('700')

    expect(screen.getByText('Canteen 1')).toBeTruthy()
    expect(screen.getByText('Canteen 2')).toBeTruthy()
    expect(screen.getByText(/Vote to see results/)).toBeTruthy()

    fireEvent.press(screen.getByLabelText('Vote for Canteen 1'))
    expect(mockVoteMutate).toHaveBeenCalledWith(
      {post: basePost.uri, option: 0},
      expect.any(Object),
    )
  })

  it('renders the horizontal 240px image carousel with separate vote pills', () => {
    renderPoll(
      makePollEmbed({
        options: [
          {
            text: 'Canteen 1',
            image: {thumb: LOCAL_BLOB_A, fullsize: LOCAL_BLOB_A},
          },
          {
            text: 'Canteen 2',
          },
        ],
      }),
    )

    expect(screen.getByTestId('pollImageGrid')).toBeTruthy()
    expect(screen.queryByTestId('pollOptionList')).toBeNull()

    const card0Style = StyleSheet.flatten(
      screen.getByTestId('pollOptionCard-0').props.style,
    ) as ViewStyle
    expect(card0Style.width).toBe(240)

    const imageButtonStyle = StyleSheet.flatten(
      screen.getByTestId('pollOptionImageButton-0').props.style,
    ) as ViewStyle
    expect(imageButtonStyle.borderRadius).toBe(32)
    expect(imageButtonStyle.borderWidth).toBe(1)
    expect(imageButtonStyle.borderColor).toBe('#d4dbe4')
    expect(imageButtonStyle.aspectRatio).toBe(1)
    expect(imageButtonStyle.overflow).toBe('hidden')

    const image = screen.getByTestId('pollOptionImage-0')
    expect(image.props.source).toEqual({uri: LOCAL_BLOB_A})
    expect(image.props.contentFit).toBe('cover')
    expect(image.props.accessibilityLabel).toBe('Canteen 1')
    expect(screen.queryByTestId('pollOptionImage-1')).toBeNull()

    const pill0Style = StyleSheet.flatten(
      screen.getByTestId('pollOptionBtn-0').props.style,
    ) as ViewStyle
    expect(pill0Style.borderRadius).toBe(999)
    expect(pill0Style.borderWidth).toBe(1)
    expect(pill0Style.borderColor).toBe('#d4dbe4')
    expect(pill0Style.minHeight).toBe(36)
    expect(pill0Style.marginTop).toBe(8)

    expect(screen.getByTestId('pollOptionBtn-1')).toBeTruthy()
    expect(screen.getByText('Canteen 1')).toBeTruthy()
    expect(screen.getByText('Canteen 2')).toBeTruthy()
    expect(screen.queryByText(/%/)).toBeNull()
    expect(screen.getByText(/Vote to see results/)).toBeTruthy()

    fireEvent.press(screen.getByTestId('pollOptionImageButton-0'))
    expect(mockVoteMutate).not.toHaveBeenCalled()

    fireEvent.press(screen.getByTestId('pollOptionBtn-0'))
    expect(mockVoteMutate).toHaveBeenCalledWith(
      {post: basePost.uri, option: 0},
      expect.any(Object),
    )

    const onError = mockVoteMutate.mock.calls[0]?.[1]?.onError
    expect(onError).toBeDefined()
    onError?.()
    expect(mockToastShow).toHaveBeenCalledWith(
      'Could not vote. Please try again.',
      {type: 'error'},
    )
  })

  it('renders compact 36px borderless square text progress bars with final-results winner emphasis', () => {
    renderPoll(
      makePollEmbed({
        options: [
          {text: 'Better', votes: 26},
          {text: 'Worse', votes: 36},
          {text: 'No difference', votes: 38},
        ],
        totalVotes: 100,
        showResults: true,
        isClosed: true,
        viewerVote: 1,
      }),
    )

    expect(screen.getByTestId('pollResultList')).toBeTruthy()

    const row0Style = StyleSheet.flatten(
      screen.getByTestId('pollResultRow-0').props.style,
    ) as ViewStyle
    expect(row0Style.gap).toBe(8)

    const pill0Style = StyleSheet.flatten(
      screen.getByTestId('pollResultPill-0').props.style,
    ) as ViewStyle
    expect(pill0Style.minHeight).toBe(36)
    expect(pill0Style.borderRadius).toBe(4)
    expect(pill0Style.borderWidth).toBeUndefined()
    expect(pill0Style.borderColor).toBeUndefined()
    expect(pill0Style.overflow).toBe('hidden')

    const bar0Style = StyleSheet.flatten(
      screen.getByTestId('pollResultBar-0').props.style,
    ) as ViewStyle
    const bar1Style = StyleSheet.flatten(
      screen.getByTestId('pollResultBar-1').props.style,
    ) as ViewStyle
    const bar2Style = StyleSheet.flatten(
      screen.getByTestId('pollResultBar-2').props.style,
    ) as ViewStyle
    expect(bar0Style.width).toBe('26%')
    expect(bar1Style.width).toBe('36%')
    expect(bar2Style.width).toBe('38%')
    expect(bar0Style.borderRadius).toBe(4)
    expect(bar1Style.borderRadius).toBe(4)
    expect(bar2Style.borderRadius).toBe(4)
    expect(bar0Style.backgroundColor).toBe('#000000@0.3')
    expect(bar1Style.backgroundColor).toBe('#000000@0.3')
    expect(bar2Style.backgroundColor).toBe('#1083fe@0.58')

    const checks = screen.getAllByTestId('pollCheckIcon')
    expect(checks).toHaveLength(1)
    expect(checks[0].props.fill).toBe('#1083fe')

    expect(screen.getByText('26%')).toBeTruthy()
    expect(screen.getByText('36%')).toBeTruthy()
    expect(screen.getByText('38%')).toBeTruthy()

    const winnerTextStyle = StyleSheet.flatten(
      screen.getByText('No difference').props.style,
    ) as TextStyle
    const winnerPercentStyle = StyleSheet.flatten(
      screen.getByText('38%').props.style,
    ) as TextStyle
    const selectedTextStyle = StyleSheet.flatten(
      screen.getByText('Worse').props.style,
    ) as TextStyle
    const loserPercentStyle = StyleSheet.flatten(
      screen.getByText('26%').props.style,
    ) as TextStyle
    expect(winnerTextStyle.fontWeight).toBe('700')
    expect(winnerPercentStyle.fontWeight).toBe('700')
    expect(selectedTextStyle.fontWeight).toBeUndefined()
    expect(loserPercentStyle.fontWeight).toBeUndefined()
    expect(selectedTextStyle.color).toBe('#000000')
  })

  it('keeps open-poll results neutral without winner emphasis', () => {
    renderPoll(
      makePollEmbed({
        options: [
          {text: 'Better', votes: 2},
          {text: 'Worse', votes: 1},
        ],
        totalVotes: 3,
        showResults: true,
        isClosed: false,
        viewerVote: 1,
      }),
    )

    const bar0Style = StyleSheet.flatten(
      screen.getByTestId('pollResultBar-0').props.style,
    ) as ViewStyle
    const bar1Style = StyleSheet.flatten(
      screen.getByTestId('pollResultBar-1').props.style,
    ) as ViewStyle
    expect(bar0Style.backgroundColor).toBe('#000000@0.3')
    expect(bar1Style.backgroundColor).toBe('#000000@0.3')

    const leadingTextStyle = StyleSheet.flatten(
      screen.getByText('Better').props.style,
    ) as TextStyle
    expect(leadingTextStyle.fontWeight).toBeUndefined()
  })

  it('renders image result rows with flush 48px thumbnails and borderless square progress bars', () => {
    renderPoll(
      makePollEmbed({
        options: [
          {
            text: 'Canteen 1',
            votes: 12,
            image: {thumb: LOCAL_BLOB_A, fullsize: LOCAL_BLOB_A},
          },
          {
            text: 'Canteen 2',
            votes: 8,
            image: {thumb: LOCAL_BLOB_B, fullsize: LOCAL_BLOB_B},
          },
        ],
        totalVotes: 20,
        showResults: true,
        isClosed: true,
        viewerVote: 1,
      }),
    )

    expect(screen.queryByTestId('pollImageGrid')).toBeNull()

    const row0 = screen.getByTestId('pollResultRow-0')
    expect(row0.props.accessibilityLabel).toBe('Canteen 1: 60%, 12 votes')
    const row0Style = StyleSheet.flatten(row0.props.style) as ViewStyle
    expect(row0Style.gap).toBe(8)

    const pill0Style = StyleSheet.flatten(
      screen.getByTestId('pollResultPill-0').props.style,
    ) as ViewStyle
    const pill1Style = StyleSheet.flatten(
      screen.getByTestId('pollResultPill-1').props.style,
    ) as ViewStyle
    expect(pill0Style.minHeight).toBe(48)
    expect(pill0Style.borderRadius).toBe(4)
    expect(pill0Style.borderWidth).toBeUndefined()
    expect(pill0Style.borderColor).toBeUndefined()
    expect(pill1Style.borderRadius).toBe(4)
    expect(pill1Style.borderWidth).toBeUndefined()
    expect(pill1Style.borderColor).toBeUndefined()

    const thumb0 = screen.getByTestId('pollResultThumb-0')
    expect(thumb0.props.source).toEqual({uri: LOCAL_BLOB_A})
    expect(thumb0.props.contentFit).toBe('cover')
    const thumb0Style = StyleSheet.flatten(thumb0.props.style) as ViewStyle
    expect(thumb0Style.width).toBe('100%')
    expect(thumb0Style.height).toBe('100%')

    const thumbButtonStyle = StyleSheet.flatten(
      screen.getByTestId('pollResultThumbButton-0').props.style,
    ) as ViewStyle
    expect(thumbButtonStyle.width).toBe(48)
    expect(thumbButtonStyle.height).toBe(48)
    expect(thumbButtonStyle.borderRadius).toBe(20)

    expect(screen.getByTestId('pollResultThumb-1')).toBeTruthy()
    const checks = screen.getAllByTestId('pollCheckIcon')
    expect(checks).toHaveLength(1)
    expect(checks[0].props.fill).toBe('#1083fe')
    expect(screen.getByText('60%')).toBeTruthy()
    expect(screen.getByText('40%')).toBeTruthy()
    expect(screen.getByText(/Final results/)).toBeTruthy()

    const bar0Style = StyleSheet.flatten(
      screen.getByTestId('pollResultBar-0').props.style,
    ) as ViewStyle
    const bar1Style = StyleSheet.flatten(
      screen.getByTestId('pollResultBar-1').props.style,
    ) as ViewStyle
    expect(bar0Style.width).toBe('60%')
    expect(bar0Style.backgroundColor).toBe('#1083fe@0.58')
    expect(bar1Style.width).toBe('40%')
    expect(bar1Style.backgroundColor).toBe('#000000@0.3')

    const winnerTextStyle = StyleSheet.flatten(
      screen.getByText('Canteen 1').props.style,
    ) as TextStyle
    const loserTextStyle = StyleSheet.flatten(
      screen.getByText('Canteen 2').props.style,
    ) as TextStyle
    expect(winnerTextStyle.fontWeight).toBe('700')
    expect(loserTextStyle.fontWeight).toBeUndefined()
  })

  it('formats result percentages with up to one decimal like X', () => {
    renderPoll(
      makePollEmbed({
        options: [
          {text: 'One', votes: 3},
          {text: 'Two', votes: 2},
          {text: 'Three', votes: 1},
          {text: 'Four', votes: 1},
        ],
        totalVotes: 7,
        showResults: true,
      }),
    )

    expect(screen.getByText('42.9%')).toBeTruthy()
    expect(screen.getByText('28.6%')).toBeTruthy()
    expect(screen.getAllByText('14.3%')).toHaveLength(2)
  })

  it('keeps quoted and ShareCard polls non-interactive without fading or leaking End poll', () => {
    setMockCurrentAccount({did: basePost.author.did})

    const {rerender} = renderPoll(
      makePollEmbed({
        options: [
          {
            text: 'Canteen 1',
            image: {thumb: LOCAL_BLOB_A, fullsize: LOCAL_BLOB_A},
          },
          {
            text: 'Canteen 2',
            image: {thumb: LOCAL_BLOB_B, fullsize: LOCAL_BLOB_B},
          },
        ],
      }),
      {isWithinQuote: true},
    )

    expect(screen.getByTestId('pollImageGrid')).toBeTruthy()
    expect(screen.getByText(/Open the original post to vote/)).toBeTruthy()
    expect(screen.queryByText('End poll')).toBeNull()

    fireEvent.press(screen.getByTestId('pollOptionBtn-0'))
    expect(mockVoteMutate).not.toHaveBeenCalled()

    rerender(
      <I18nProvider i18n={i18n}>
        <PollEmbed
          post={basePost}
          embed={makePollEmbed()}
          viewContext={PostEmbedViewContext.ShareCard}
        />
      </I18nProvider>,
    )

    expect(screen.queryByText('End poll')).toBeNull()
    expect(screen.getByText(/Vote to see results/)).toBeTruthy()
    const shareBtnStyle = StyleSheet.flatten(
      screen.getByTestId('pollOptionBtn-0').props.style,
    ) as ViewStyle
    expect(shareBtnStyle.opacity).toBeUndefined()
  })

  it('falls back to text when image URLs are external or fail to load', () => {
    const {rerender} = renderPoll(
      makePollEmbed({
        options: [
          {
            text: 'Canteen 1',
            image: {
              thumb: 'https://cdn.bsky.app/img/feed_thumbnail/plain/did/x',
              fullsize: 'https://cdn.bsky.app/img/feed_fullsize/plain/did/x',
            },
          },
          {text: 'Canteen 2'},
        ],
      }),
    )

    expect(screen.queryByTestId('pollImageGrid')).toBeNull()
    expect(screen.getByTestId('pollOptionList')).toBeTruthy()
    expect(screen.UNSAFE_queryAllByType('ExpoImage' as never)).toHaveLength(0)
    fireEvent.press(screen.getByLabelText('Vote for Canteen 1'))
    expect(mockVoteMutate).toHaveBeenCalledWith(
      {post: basePost.uri, option: 0},
      expect.any(Object),
    )

    mockVoteMutate.mockClear()
    rerender(
      <I18nProvider i18n={i18n}>
        <PollEmbed
          post={basePost}
          embed={makePollEmbed({
            options: [
              {
                text: 'Canteen 1',
                image: {thumb: LOCAL_BLOB_A, fullsize: LOCAL_BLOB_A},
              },
              {text: 'Canteen 2'},
            ],
          })}
        />
      </I18nProvider>,
    )

    expect(screen.getByTestId('pollImageGrid')).toBeTruthy()
    fireEvent(screen.getByTestId('pollOptionImage-0'), 'error')

    expect(screen.queryByTestId('pollImageGrid')).toBeNull()
    expect(screen.getByTestId('pollOptionList')).toBeTruthy()
    expect(screen.UNSAFE_queryAllByType('ExpoImage' as never)).toHaveLength(0)
    fireEvent.press(screen.getByTestId('pollOptionBtn-0'))
    expect(mockVoteMutate).toHaveBeenCalledWith(
      {post: basePost.uri, option: 0},
      expect.any(Object),
    )
  })
})
