import {useState} from 'react'
import {type StyleProp, View, type ViewStyle} from 'react-native'
import {getBlobCidString} from '@atproto/lex'

import {resolveLocalAssetUrl} from '#/lib/media/localAsset'
import {atoms as a} from '#/alf'
import {ButtonIcon} from '#/components/Button'
import {Globe_Stroke2_Corner0_Rounded as GlobeIcon} from '#/components/icons/Globe'
import {Image} from '#/components/images/AuthenticatedImage'
import {type ProfileLink} from '../types'

/**
 * Where a link's favicon loads from. Icons stored as blobs resolve to the
 * local open-campus blob endpoint; externally hosted icon URLs are rejected so
 * a profile never hotlinks a third-party favicon.
 */
export function linkFaviconUrl(
  link: ProfileLink,
  _did?: string,
): string | undefined {
  if (link.icon) {
    return resolveLocalAssetUrl(`cid:${getBlobCidString(link.icon)}`)
  }
  return resolveLocalAssetUrl(link.iconUrl)
}

/**
 * A link's stored favicon. Shows `fallback` if the CDN won't serve it, for
 * example after the blob is taken down.
 */
export function LinkFavicon({
  uri,
  size,
  fallback,
  style,
}: {
  uri: string
  size: number
  fallback: React.ReactNode
  style?: StyleProp<ViewStyle>
}) {
  const [failed, setFailed] = useState(false)
  const localUri = resolveLocalAssetUrl(uri)
  if (failed || !localUri) return fallback
  return (
    <View style={[a.align_center, a.justify_center, style]}>
      <Image
        source={{uri: localUri}}
        style={{width: size, height: size, borderRadius: size / 6}}
        accessibilityIgnoresInvertColors
        onError={() => setFailed(true)}
      />
    </View>
  )
}

/** Fills the slot a `ButtonIcon` would, so favicon and logo pills line up. */
export function ButtonFavicon({uri}: {uri: string}) {
  return (
    <LinkFavicon
      uri={uri}
      size={16}
      fallback={<ButtonIcon icon={GlobeIcon} />}
      // ButtonIcon's slot for small buttons
      style={{width: 17, height: 17, marginHorizontal: -2}}
    />
  )
}
