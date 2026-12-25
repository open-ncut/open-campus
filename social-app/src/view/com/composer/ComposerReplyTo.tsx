import {useCallback, useMemo, useState} from 'react'
import {LayoutAnimation, Pressable, View} from 'react-native'
import {msg} from '@lingui/core/macro'
import {useLingui} from '@lingui/react'
import {Trans} from '@lingui/react/macro'

import {resolveLocalAssetUrl} from '#/lib/media/localAsset'
import {sanitizeDisplayName} from '#/lib/strings/display-names'
import {sanitizeHandle} from '#/lib/strings/handles'
import {type ComposerOptsPostRef} from '#/state/shell/composer'
import {PreviewableUserAvatar} from '#/view/com/util/UserAvatarInteractive'
import {atoms as a, useTheme, utils, web} from '#/alf'
import {Image} from '#/components/images/AuthenticatedImage'
import {QuoteEmbed} from '#/components/Post/Embed'
import {ProfileBadges} from '#/components/ProfileBadges'
import {Text} from '#/components/Typography'
import {type app} from '#/lexicons'
import {
  view as appBskyEmbedGalleryView,
  viewImage as appBskyEmbedGalleryViewImage,
} from '#/lexicons/app/bsky/embed/gallery'
import {view as appBskyEmbedImagesView} from '#/lexicons/app/bsky/embed/images'
import {
  view as appBskyEmbedRecordView,
  viewRecord as appBskyEmbedRecordViewRecord,
} from '#/lexicons/app/bsky/embed/record'
import {
  view as appBskyEmbedRecordWithMediaView,
} from '#/lexicons/app/bsky/embed/recordWithMedia'
import {main as appBskyFeedPost} from '#/lexicons/app/bsky/feed/post'
import * as bsky from '#/types/bsky'
import {parseEmbed} from '#/types/bsky/post'

export function ComposerReplyTo({replyTo}: {replyTo: ComposerOptsPostRef}) {
  const t = useTheme()
  const {_} = useLingui()
  const {embed} = replyTo
  const pronouns = replyTo.moderation?.ui('profileView').blur
    ? undefined
    : replyTo.author.pronouns?.trim()

  const [showFull, setShowFull] = useState(false)

  const onPress = useCallback(() => {
    setShowFull(prev => !prev)
    LayoutAnimation.configureNext({
      duration: 350,
      update: {type: 'spring', springDamping: 0.7},
    })
  }, [])

  const quoteEmbed = useMemo(() => {
    if (
      bsky.isType(appBskyEmbedRecordView, embed) &&
      bsky.isType(appBskyEmbedRecordViewRecord, embed.record) &&
      bsky.isType(appBskyFeedPost, embed.record.value)
    ) {
      return embed
    } else if (
      bsky.isType(appBskyEmbedRecordWithMediaView, embed) &&
      bsky.isType(appBskyEmbedRecordViewRecord, embed.record.record) &&
      bsky.isType(appBskyFeedPost, embed.record.record.value)
    ) {
      return embed.record
    }
    return null
  }, [embed])
  const parsedQuoteEmbed = quoteEmbed
    ? parseEmbed({
        $type: 'app.bsky.embed.record#view',
        ...quoteEmbed,
      })
    : null

  const {images, totalNumber} = useMemo(() => {
    if (bsky.isType(appBskyEmbedImagesView, embed)) {
      return {images: embed.images, totalNumber: embed.images.length}
    } else if (bsky.isType(appBskyEmbedGalleryView, embed)) {
      return {
        images: galleryItemsToImages(embed.items),
        totalNumber: embed.items.length,
      }
    } else if (bsky.isType(appBskyEmbedRecordWithMediaView, embed)) {
      if (bsky.isType(appBskyEmbedImagesView, embed.media)) {
        return {
          images: embed.media.images,
          totalNumber: embed.media.images.length,
        }
      } else if (bsky.isType(appBskyEmbedGalleryView, embed.media)) {
        return {
          images: galleryItemsToImages(embed.media.items),
          totalNumber: embed.media.items.length,
        }
      }
    }
    return {images: [], totalNumber: 0}
  }, [embed])

  return (
    <Pressable
      style={[
        a.flex_row,
        a.align_start,
        a.pt_xs,
        a.pb_lg,
        a.mb_md,
        a.mx_lg,
        a.border_b,
        t.atoms.border_contrast_medium,
        web(a.user_select_text),
      ]}
      onPress={onPress}
      accessibilityRole="button"
      accessibilityLabel={_(
        msg`Expand or collapse the full post you are replying to`,
      )}
      accessibilityHint="">
      <PreviewableUserAvatar
        size={42}
        profile={replyTo.author}
        moderation={replyTo.moderation?.ui('avatar')}
        type={replyTo.author.associated?.labeler ? 'labeler' : 'user'}
        disableNavigation={true}
      />
      <View style={[a.flex_1, a.pl_md, a.pr_sm, a.gap_2xs]}>
        <View style={[a.flex_row, a.align_center, a.pr_xs]}>
          <Text
            style={[a.font_semi_bold, a.text_md, a.leading_snug, a.flex_shrink]}
            numberOfLines={1}
            emoji>
            {sanitizeDisplayName(
              replyTo.author.displayName ||
                sanitizeHandle(replyTo.author.handle),
            )}
          </Text>
          <ProfileBadges profile={replyTo.author} size="sm" style={[a.pl_xs]} />
          {pronouns && (
            // the display name truncates first so pronouns stay whole
            <Text
              emoji
              numberOfLines={1}
              testID="composerReplyToPronouns"
              style={[
                {paddingLeft: 10},
                a.flex_shrink_0,
                a.text_md,
                a.leading_snug,
                // matches the profile header's handle row
                {color: t.palette.contrast_600},
                web({unicodeBidi: 'isolate'}),
              ]}>
              {pronouns}
            </Text>
          )}
        </View>
        <View style={[a.flex_row, a.gap_md]}>
          <View style={[a.flex_1, a.flex_grow]}>
            <Text
              style={[a.text_md, a.leading_snug, t.atoms.text_contrast_high]}
              numberOfLines={!showFull ? 6 : undefined}
              emoji>
              {replyTo.text}
            </Text>
          </View>
          {images && !replyTo.moderation?.ui('contentMedia').blur && (
            <ComposerReplyToImages images={images} totalNumber={totalNumber} />
          )}
        </View>
        {showFull && parsedQuoteEmbed && parsedQuoteEmbed.type === 'post' && (
          <QuoteEmbed embed={parsedQuoteEmbed} linkDisabled />
        )}
      </View>
    </Pressable>
  )
}

function galleryItemsToImages(
  items: app.bsky.embed.gallery.View['items'],
): app.bsky.embed.images.ViewImage[] {
  // The reply-to thumbnail only renders up to 4 tiles; slicing here keeps
  // the existing layout switch valid for galleries up to 10 items.
  return items
    .filter(item => bsky.isType(appBskyEmbedGalleryViewImage, item))
    .slice(0, 4)
    .map(item => ({
      thumb: item.thumbnail,
      fullsize: item.fullsize,
      alt: item.alt,
      aspectRatio: item.aspectRatio,
    }))
}

function ComposerReplyToImage({
  image,
}: {
  image: app.bsky.embed.images.ViewImage
}) {
  const t = useTheme()
  const uri = resolveLocalAssetUrl(image.thumb)
  if (!uri) {
    return (
      <View
        style={[a.flex_1, t.atoms.bg_contrast_25]}
        accessibilityLabel={image.alt}
        accessibilityHint=""
      />
    )
  }
  return (
    <Image
      source={{uri}}
      style={[a.flex_1]}
      accessibilityIgnoresInvertColors
      useAppleWebpCodec
    />
  )
}

function ComposerReplyToImages({
  images,
  totalNumber,
}: {
  images: app.bsky.embed.images.ViewImage[]
  totalNumber: number
}) {
  const t = useTheme()

  return (
    <View
      style={[
        a.rounded_xs,
        a.overflow_hidden,
        a.mt_2xs,
        a.mx_xs,
        {
          height: 64,
          width: 64,
        },
      ]}>
      {(images.length === 1 && <ComposerReplyToImage image={images[0]} />) ||
        (images.length === 2 && (
          <View style={[a.flex_1, a.flex_row, a.gap_2xs]}>
            <ComposerReplyToImage image={images[0]} />
            <ComposerReplyToImage image={images[1]} />
          </View>
        )) ||
        (images.length === 3 && (
          <View style={[a.flex_1, a.flex_row, a.gap_2xs]}>
            <ComposerReplyToImage image={images[0]} />
            <View style={[a.flex_1, a.gap_2xs]}>
              <ComposerReplyToImage image={images[1]} />
              <ComposerReplyToImage image={images[2]} />
            </View>
          </View>
        )) ||
        (images.length === 4 && (
          <View style={[a.flex_1, a.gap_2xs]}>
            <View style={[a.flex_1, a.flex_row, a.gap_2xs]}>
              <ComposerReplyToImage image={images[0]} />
              <ComposerReplyToImage image={images[1]} />
            </View>
            <View style={[a.flex_1, a.flex_row, a.gap_2xs]}>
              <ComposerReplyToImage image={images[2]} />
              <View style={[a.relative, a.flex_1]}>
                <ComposerReplyToImage image={images[3]} />
                {totalNumber > 4 && (
                  <View
                    style={[
                      a.absolute,
                      a.inset_0,
                      a.align_center,
                      a.justify_center,
                      {backgroundColor: utils.alpha(t.palette.black, 0.6)},
                    ]}>
                    <Text
                      style={[
                        a.text_xs,
                        a.text_center,
                        t.atoms.shadow_sm,
                        {color: t.palette.white},
                      ]}>
                      <Trans comment="Number of images beyond the first 3">
                        +{totalNumber - 3}
                      </Trans>
                    </Text>
                  </View>
                )}
              </View>
            </View>
          </View>
        ))}
    </View>
  )
}
