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
  _trends: Trend[],
  _copy: TrendingWidgetCopy,
  _recId?: string,
  _accentColors?: TrendingWidgetAccentColors,
) {}
