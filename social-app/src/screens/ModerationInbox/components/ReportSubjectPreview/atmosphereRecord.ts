import {
  selfLabels as comAtprotoLabelDefsSelfLabels,
} from '#/lexicons/com/atproto/label/defs'
import {
  $type as placeStreamLivestreamType,
  main as placeStreamLivestream,
} from '#/lexicons/place/stream/livestream'
import {
  $type as siteStandardDocumentType,
  main as siteStandardDocument,
} from '#/lexicons/site/standard/document'
import {
  $type as siteStandardPublicationType,
  main as siteStandardPublication,
} from '#/lexicons/site/standard/publication'
import {
  $type as socialGrainGalleryType,
  main as socialGrainGallery,
} from '#/lexicons/social/grain/gallery'
import * as bsky from '#/types/bsky'

/** Text and self-labels from the inbox record, validated for its collection. */
export function getAtmosphereRecord(collection: string, record: unknown) {
  switch (collection) {
    case siteStandardDocumentType:
      if (bsky.matches(siteStandardDocument, record)) {
        return {
          title: record.title,
          description: record.description,
          labels: getSelfLabels(record.labels),
        }
      }
      break
    case siteStandardPublicationType:
      if (bsky.matches(siteStandardPublication, record)) {
        return {
          title: record.name,
          description: record.description,
          labels: getSelfLabels(record.labels),
        }
      }
      break
    case socialGrainGalleryType:
      if (bsky.matches(socialGrainGallery, record)) {
        return {
          title: record.title,
          description: record.description,
          labels: getSelfLabels(record.labels),
        }
      }
      break
    case placeStreamLivestreamType:
      if (bsky.matches(placeStreamLivestream, record)) {
        return {title: record.title, description: undefined, labels: undefined}
      }
      break
  }
}

function getSelfLabels(labels: unknown) {
  return bsky.matches(comAtprotoLabelDefsSelfLabels, labels)
    ? labels.values
    : undefined
}
