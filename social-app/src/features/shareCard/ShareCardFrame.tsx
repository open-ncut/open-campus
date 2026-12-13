import {type ReactNode} from 'react'
import {type LayoutChangeEvent, View} from 'react-native'
// @ts-expect-error missing types
import QRCode from 'react-native-qrcode-styled'
import {useLingui} from '@lingui/react/macro'

import {Logo} from '#/view/icons/Logo'
import {atoms as a} from '#/alf'
import {Image_Stroke2_Corner2_Rounded as ImageIcon} from '#/components/icons/Image'
import {Loader} from '#/components/Loader'
import {Text} from '#/components/Typography'
import {getShareCardPalette, type ShareCardPalette} from './helpers'

export {getShareCardPalette, type ShareCardPalette}

export const OUTER_PADDING = 40
const WINDOW_RADIUS = 10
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
              testID="shareCardActionbar"
              style={{
                height: ACTIONBAR_HEIGHT,
                flexDirection: 'row',
                alignItems: 'center',
                borderTopWidth: 1,
                borderTopColor: palette.softBorder,
                paddingLeft: CONTENT_PADDING,
                paddingRight: 16,
                backgroundColor: palette.actionbarBg,
              }}>
              <View style={[a.flex_row, a.align_center, a.gap_sm, a.flex_shrink]}>
                <Logo
                  width={32}
                  fill={palette.brandAccent}
                  allowVariants={false}
                />
                <Text
                  numberOfLines={1}
                  style={[
                    a.flex_shrink,
                    a.text_lg,
                    a.font_bold,
                    {
                      lineHeight: 22,
                      color: palette.ink,
                    },
                  ]}
                  maxFontSizeMultiplier={1.2}>
                  {l`Join the conversation`}
                </Text>
              </View>
              <View
                style={{
                  flexGrow: 1,
                  flexShrink: shareLink.suffix ? 0 : 1,
                  minWidth: 88,
                  alignItems: 'flex-end',
                  marginLeft: 12,
                  paddingRight: 12,
                }}>
                {qrShareUrl ? (
                  <>
                    <Text
                      numberOfLines={1}
                      style={[
                        a.text_xs,
                        {
                          lineHeight: 16,
                          color: palette.muted,
                        },
                      ]}
                      maxFontSizeMultiplier={1.2}>
                      {shareLink.prefix}
                    </Text>
                    {shareLink.suffix ? (
                      <Text
                        numberOfLines={1}
                        style={[
                          a.text_lg,
                          a.font_bold,
                          {
                            lineHeight: 22,
                            color: palette.ink,
                          },
                        ]}
                        maxFontSizeMultiplier={1.2}>
                        {shareLink.suffix}
                      </Text>
                    ) : null}
                  </>
                ) : null}
              </View>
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
            </View>
          </View>
        </View>
      </View>
    </View>
  )
}
