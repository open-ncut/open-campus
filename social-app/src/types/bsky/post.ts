import {type $Typed} from '@atproto/lex'

import {type app, type social} from '#/lexicons'
import {
  view as appBskyEmbedExternalView,
} from '#/lexicons/app/bsky/embed/external'
import {
  view as appBskyEmbedGalleryView,
} from '#/lexicons/app/bsky/embed/gallery'
import {view as appBskyEmbedImagesView} from '#/lexicons/app/bsky/embed/images'
import {
  view as appBskyEmbedRecordView,
  viewBlocked as appBskyEmbedRecordViewBlocked,
  viewDetached as appBskyEmbedRecordViewDetached,
  viewNotFound as appBskyEmbedRecordViewNotFound,
  viewRecord as appBskyEmbedRecordViewRecord,
} from '#/lexicons/app/bsky/embed/record'
import {
  view as appBskyEmbedRecordWithMediaView,
} from '#/lexicons/app/bsky/embed/recordWithMedia'
import {view as appBskyEmbedVideoView} from '#/lexicons/app/bsky/embed/video'
import {
  generatorView as appBskyFeedDefsGeneratorView,
} from '#/lexicons/app/bsky/feed/defs'
import {
  listView as appBskyGraphDefsListView,
  starterPackViewBasic as appBskyGraphDefsStarterPackViewBasic,
} from '#/lexicons/app/bsky/graph/defs'
import {
  labelerView as appBskyLabelerDefsLabelerView,
} from '#/lexicons/app/bsky/labeler/defs'
import {
  view as socialOpencampusEmbedPollView,
} from '#/lexicons/social/opencampus/embed/poll'
import {isType} from '#/types/bsky'

export type Embed =
  | {
      type: 'post'
      view: $Typed<app.bsky.embed.record.ViewRecord>
    }
  | {
      type: 'post_not_found'
      view: $Typed<app.bsky.embed.record.ViewNotFound>
    }
  | {
      type: 'post_blocked'
      view: $Typed<app.bsky.embed.record.ViewBlocked>
    }
  | {
      type: 'post_detached'
      view: $Typed<app.bsky.embed.record.ViewDetached>
    }
  | {
      type: 'feed'
      view: $Typed<app.bsky.feed.defs.GeneratorView>
    }
  | {
      type: 'list'
      view: $Typed<app.bsky.graph.defs.ListView>
    }
  | {
      type: 'labeler'
      view: $Typed<app.bsky.labeler.defs.LabelerView>
    }
  | {
      type: 'starter_pack'
      view: $Typed<app.bsky.graph.defs.StarterPackViewBasic>
    }
  | {
      type: 'images'
      view: $Typed<app.bsky.embed.images.View>
    }
  | {
      type: 'gallery'
      view: $Typed<app.bsky.embed.gallery.View>
    }
  | {
      type: 'link'
      view: $Typed<app.bsky.embed.external.View>
    }
  | {
      type: 'video'
      view: $Typed<app.bsky.embed.video.View>
    }
  | {
      type: 'poll'
      view: $Typed<social.opencampus.embed.poll.View>
    }
  | {
      type: 'post_with_media'
      view: Embed
      media: Embed
    }
  | {
      type: 'unknown'
      view: null
    }

export type EmbedType<T extends Embed['type']> = Extract<Embed, {type: T}>

export function parseEmbedRecordView({
  record,
}: app.bsky.embed.record.View): Embed {
  if (isType(appBskyEmbedRecordViewRecord, record)) {
    return {
      type: 'post',
      view: record,
    }
  } else if (isType(appBskyEmbedRecordViewNotFound, record)) {
    return {
      type: 'post_not_found',
      view: record,
    }
  } else if (isType(appBskyEmbedRecordViewBlocked, record)) {
    return {
      type: 'post_blocked',
      view: record,
    }
  } else if (isType(appBskyEmbedRecordViewDetached, record)) {
    return {
      type: 'post_detached',
      view: record,
    }
  } else if (isType(appBskyFeedDefsGeneratorView, record)) {
    return {
      type: 'feed',
      view: record,
    }
  } else if (isType(appBskyGraphDefsListView, record)) {
    return {
      type: 'list',
      view: record,
    }
  } else if (isType(appBskyLabelerDefsLabelerView, record)) {
    return {
      type: 'labeler',
      view: record,
    }
  } else if (isType(appBskyGraphDefsStarterPackViewBasic, record)) {
    return {
      type: 'starter_pack',
      view: record,
    }
  } else {
    return {
      type: 'unknown',
      view: null,
    }
  }
}

export function parseEmbed(
  embed:
    | app.bsky.feed.defs.PostView['embed']
    | $Typed<social.opencampus.embed.poll.View>,
): Embed {
  if (isType(socialOpencampusEmbedPollView, embed)) {
    return {
      type: 'poll',
      view: embed,
    }
  } else if (isType(appBskyEmbedImagesView, embed)) {
    return {
      type: 'images',
      view: embed,
    }
  } else if (isType(appBskyEmbedGalleryView, embed)) {
    return {
      type: 'gallery',
      view: embed,
    }
  } else if (isType(appBskyEmbedExternalView, embed)) {
    return {
      type: 'link',
      view: embed,
    }
  } else if (isType(appBskyEmbedVideoView, embed)) {
    return {
      type: 'video',
      view: embed,
    }
  } else if (isType(appBskyEmbedRecordView, embed)) {
    return parseEmbedRecordView(embed)
  } else if (isType(appBskyEmbedRecordWithMediaView, embed)) {
    return {
      type: 'post_with_media',
      view: parseEmbedRecordView(embed.record),
      media: parseEmbed(embed.media),
    }
  } else {
    return {
      type: 'unknown',
      view: null,
    }
  }
}
