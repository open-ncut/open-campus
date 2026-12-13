import {type ReactNode} from 'react'
import {type LayoutChangeEvent, Platform, View} from 'react-native'
// @ts-expect-error missing types
import QRCode from 'react-native-qrcode-styled'
import {useLingui} from '@lingui/react/macro'

import {Logo} from '#/view/icons/Logo'
import {atoms as a, ThemeProvider} from '#/alf'
import {useThemeName} from '#/alf/util/useColorModeTheme'
import {Image_Stroke2_Corner2_Rounded as ImageIcon} from '#/components/icons/Image'
import {Loader} from '#/components/Loader'
import {Text} from '#/components/Typography'

export const OUTER_PADDING = 40
export const WINDOW_RADIUS = 10
export const WINDOW_BORDER_WIDTH = 1
export const CONTENT_PADDING = 24
export const ACTIONBAR_HEIGHT = 64
export const SHARE_CARD_FADE_HEIGHT = 160

const WINDOW_SHADOW_LAYERS = [
  {spread: 28, opacity: 0.012, offsetY: 10},
  {spread: 22, opacity: 0.016, offsetY: 8},
  {spread: 16, opacity: 0.02, offsetY: 6},
  {spread: 11, opacity: 0.025, offsetY: 5},
  {spread: 7, opacity: 0.03, offsetY: 4},
  {spread: 3, opacity: 0.035, offsetY: 3},
] as const

const QR_SIZE = 48
const QR_TILE_PADDING = 4
const BRAND_BLUE = '#3584E4'

export const LIGHT_PALETTE = {
  cardBg: '#FFFFFF',
  actionbarBg: '#F6F5F4',
  ink: '#241F31',
  muted: '#5E5C64',
  softBg: '#F6F5F4',
  softBorder: 'transparent',
  windowBorder: 'rgba(0,0,0,0.18)',
  fadeStart: 'rgba(255,255,255,0)',
  qrInk: '#241F31',
}

export const DARK_PALETTE = {
  cardBg: '#242424',
  actionbarBg: '#303030',
  ink: '#FFFFFF',
  muted: '#C0BFBC',
  softBg: '#303030',
  softBorder: 'rgba(255,255,255,0.08)',
  windowBorder: 'rgba(255,255,255,0.16)',
  fadeStart: 'rgba(36,36,36,0)',
  qrInk: '#FFFFFF',
}

export type ShareCardPalette = typeof LIGHT_PALETTE

export const CARD_FONT_FAMILY = Platform.select({
  web: 'Cantarell, "Adwaita Sans", system-ui, sans-serif',
  default: undefined,
})

function splitShareLink(url: string): {prefix: string; suffix: string} {
  const display = url.replace(/^https?:\/\//i, '')
  const marker = '/s/'
  const index = display.indexOf(marker)
  if (index === -1) {
    return {prefix: display, suffix: ''}
  }
  return {
    prefix: display.slice(0, index + marker.length),
    suffix: display.slice(index + marker.length),
  }
}

/**
 * Renders the floating GNOME-style window frame, soft outer shadow mat,
 * and persistent QR action bar footer around share card content.
 */
export function ShareCardFrame({
  palette,
  cardWidth,
  qrShareUrl,
  qrLoading,
  onFooterLayout,
  children,
}: {
  palette: ShareCardPalette
  cardWidth: number
  qrShareUrl: string
  qrLoading: boolean
  onFooterLayout: (event: LayoutChangeEvent) => void
  children: ReactNode
}) {
  const {t: l} = useLingui()
  const themeName = useThemeName()
  const shareLink = splitShareLink(qrShareUrl)

  return (
    <View
      style={{
        width: cardWidth,
        backgroundColor: 'transparent',
      }}>
      <View style={{padding: OUTER_PADDING}}>
        <View style={{position: 'relative'}}>
          {WINDOW_SHADOW_LAYERS.map(layer => (
            <View
              key={layer.spread}
              pointerEvents="none"
              style={{
                position: 'absolute',
                left: -layer.spread,
                right: -layer.spread,
                top: layer.offsetY - layer.spread,
                bottom: -layer.spread - layer.offsetY,
                borderRadius: WINDOW_RADIUS + layer.spread,
                backgroundColor: `rgba(36,31,49,${layer.opacity})`,
              }}
            />
          ))}

          <View
            style={{
              backgroundColor: palette.cardBg,
              borderRadius: WINDOW_RADIUS,
              borderWidth: WINDOW_BORDER_WIDTH,
              borderColor: palette.windowBorder,
              overflow: 'hidden',
            }}>
            <View style={{padding: CONTENT_PADDING}}>{children}</View>

            <View
              onLayout={onFooterLayout}
              style={{
                height: ACTIONBAR_HEIGHT,
                flexDirection: 'row',
                alignItems: 'center',
                paddingHorizontal: 16,
                backgroundColor: palette.actionbarBg,
              }}>
              <View style={[a.flex_row, a.align_center, {gap: 8}]}>
                <Logo width={32} fill={BRAND_BLUE} allowVariants={false} />
                <Text
                  numberOfLines={1}
                  style={{
                    fontFamily: CARD_FONT_FAMILY,
                    fontSize: 17,
                    lineHeight: 22,
                    fontWeight: '700',
                    color: palette.ink,
                  }}
                  maxFontSizeMultiplier={1.2}>
                  {l`Join the conversation`}
                </Text>
              </View>
              <View
                style={{
                  flex: 1,
                  alignItems: 'flex-end',
                  marginLeft: 12,
                  paddingRight: 12,
                }}>
                {qrShareUrl ? (
                  <>
                    <Text
                      numberOfLines={1}
                      style={{
                        fontFamily: CARD_FONT_FAMILY,
                        fontSize: 12,
                        lineHeight: 16,
                        color: palette.ink,
                      }}
                      maxFontSizeMultiplier={1.2}>
                      {shareLink.prefix}
                    </Text>
                    {shareLink.suffix ? (
                      <Text
                        numberOfLines={1}
                        style={{
                          fontFamily: CARD_FONT_FAMILY,
                          fontSize: 18,
                          lineHeight: 22,
                          fontWeight: '700',
                          color: palette.ink,
                        }}
                        maxFontSizeMultiplier={1.2}>
                        {shareLink.suffix}
                      </Text>
                    ) : null}
                  </>
                ) : null}
              </View>
              <ThemeProvider theme={themeName}>
                <View
                  style={{
                    width: QR_SIZE + QR_TILE_PADDING * 2,
                    height: QR_SIZE + QR_TILE_PADDING * 2,
                    alignItems: 'center',
                    justifyContent: 'center',
                  }}>
                  {qrShareUrl ? (
                    <QRCode
                      data={qrShareUrl}
                      style={{
                        width: QR_SIZE,
                        height: QR_SIZE,
                        backgroundColor: 'transparent',
                      }}
                      pieceSize={4}
                      padding={4}
                      pieceCornerType="rounded"
                      pieceBorderRadius={1}
                      pieceScale={0.94}
                      color={palette.qrInk}
                      outerEyesOptions={{
                        borderRadius: 2,
                        color: palette.qrInk,
                      }}
                      innerEyesOptions={{
                        borderRadius: 1,
                        color: palette.qrInk,
                      }}
                    />
                  ) : qrLoading ? (
                    <Loader size="md" />
                  ) : (
                    <ImageIcon size="md" fill={palette.qrInk} />
                  )}
                </View>
              </ThemeProvider>
            </View>
          </View>
        </View>
      </View>
    </View>
  )
}
