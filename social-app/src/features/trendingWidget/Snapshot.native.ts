import * as persisted from '#/state/persisted'
import {getAccentThemes, resolveAccent} from '#/alf'
import {createWidgetTopicUrl} from '#/features/trendingWidget/links'
import TrendingTopicsWidget from '#/features/trendingWidget/TrendingTopicsWidget'
import {type app} from '#/lexicons'

export type TrendingWidgetAccentColors = {
  light: string
  dark: string
}

export type TrendingWidgetCopy = {
  emptyMessage: string
  shortTitle: string
  title: string
}

type Trend = app.bsky.unspecced.getTrends.$OutputBody['trends'][number]

export function updateTrendingWidgetSnapshot(
  trends: Trend[],
  copy: TrendingWidgetCopy,
  recId?: string,
  accentColors?: TrendingWidgetAccentColors,
) {
  const fallbackThemes = accentColors
    ? undefined
    : getAccentThemes(resolveAccent(persisted.get('accent')))
  const accentColorLight =
    accentColors?.light ?? fallbackThemes!.light.palette.primary_500
  const accentColorDark =
    accentColors?.dark ?? fallbackThemes!.dark.palette.primary_500

  TrendingTopicsWidget.updateSnapshot({
    accentColorLight,
    accentColorDark,
    emptyMessage: copy.emptyMessage,
    shortTitle: copy.shortTitle,
    title: copy.title,
    topics: trends.map((trend, index) => ({
      displayName: trend.displayName,
      description: trend.description,
      destination: createWidgetTopicUrl(trend.link, {rank: index + 1, recId}),
    })),
  })
}
