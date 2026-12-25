import {applicationId} from 'expo-application'

import {HELP_DESK_URL} from '#/lib/constants'
import {type ParsedReportSubject} from '#/components/moderation/ReportDialog/types'
import {IS_ANDROID, IS_IOS, IS_WEB, OPEN_CAMPUS_CLOSED} from '#/env'
import {type com, type tools} from '#/lexicons'
import {
  reasonAppeal as comAtprotoModerationDefsReasonAppeal,
  reasonMisleading as comAtprotoModerationDefsReasonMisleading,
  reasonOther as comAtprotoModerationDefsReasonOther,
  reasonRude as comAtprotoModerationDefsReasonRude,
  reasonSexual as comAtprotoModerationDefsReasonSexual,
  reasonSpam as comAtprotoModerationDefsReasonSpam,
  reasonViolation as comAtprotoModerationDefsReasonViolation,
} from '#/lexicons/com/atproto/moderation/defs'
import {
  reasonAppeal as toolsOzoneReportDefsReasonAppeal,
  reasonChildSafetyCSAM as toolsOzoneReportDefsReasonChildSafetyCSAM,
  reasonChildSafetyGroom as toolsOzoneReportDefsReasonChildSafetyGroom,
  reasonChildSafetyHarassment as toolsOzoneReportDefsReasonChildSafetyHarassment,
  reasonChildSafetyOther as toolsOzoneReportDefsReasonChildSafetyOther,
  reasonChildSafetyPrivacy as toolsOzoneReportDefsReasonChildSafetyPrivacy,
  reasonHarassmentDoxxing as toolsOzoneReportDefsReasonHarassmentDoxxing,
  reasonHarassmentHateSpeech as toolsOzoneReportDefsReasonHarassmentHateSpeech,
  reasonHarassmentOther as toolsOzoneReportDefsReasonHarassmentOther,
  reasonHarassmentTargeted as toolsOzoneReportDefsReasonHarassmentTargeted,
  reasonHarassmentTroll as toolsOzoneReportDefsReasonHarassmentTroll,
  reasonMisleadingBot as toolsOzoneReportDefsReasonMisleadingBot,
  reasonMisleadingElections as toolsOzoneReportDefsReasonMisleadingElections,
  reasonMisleadingImpersonation as toolsOzoneReportDefsReasonMisleadingImpersonation,
  reasonMisleadingOther as toolsOzoneReportDefsReasonMisleadingOther,
  reasonMisleadingScam as toolsOzoneReportDefsReasonMisleadingScam,
  reasonMisleadingSpam as toolsOzoneReportDefsReasonMisleadingSpam,
  reasonOther as toolsOzoneReportDefsReasonOther,
  reasonRuleBanEvasion as toolsOzoneReportDefsReasonRuleBanEvasion,
  reasonRuleOther as toolsOzoneReportDefsReasonRuleOther,
  reasonRuleProhibitedSales as toolsOzoneReportDefsReasonRuleProhibitedSales,
  reasonRuleSiteSecurity as toolsOzoneReportDefsReasonRuleSiteSecurity,
  reasonSelfHarmContent as toolsOzoneReportDefsReasonSelfHarmContent,
  reasonSelfHarmED as toolsOzoneReportDefsReasonSelfHarmED,
  reasonSelfHarmOther as toolsOzoneReportDefsReasonSelfHarmOther,
  reasonSelfHarmStunts as toolsOzoneReportDefsReasonSelfHarmStunts,
  reasonSelfHarmSubstances as toolsOzoneReportDefsReasonSelfHarmSubstances,
  reasonSexualAbuseContent as toolsOzoneReportDefsReasonSexualAbuseContent,
  reasonSexualAnimal as toolsOzoneReportDefsReasonSexualAnimal,
  reasonSexualDeepfake as toolsOzoneReportDefsReasonSexualDeepfake,
  reasonSexualNCII as toolsOzoneReportDefsReasonSexualNCII,
  reasonSexualOther as toolsOzoneReportDefsReasonSexualOther,
  reasonSexualUnlabeled as toolsOzoneReportDefsReasonSexualUnlabeled,
  reasonViolenceAnimal as toolsOzoneReportDefsReasonViolenceAnimal,
  reasonViolenceExtremistContent as toolsOzoneReportDefsReasonViolenceExtremistContent,
  reasonViolenceGlorification as toolsOzoneReportDefsReasonViolenceGlorification,
  reasonViolenceGraphicContent as toolsOzoneReportDefsReasonViolenceGraphicContent,
  reasonViolenceOther as toolsOzoneReportDefsReasonViolenceOther,
  reasonViolenceThreats as toolsOzoneReportDefsReasonViolenceThreats,
  reasonViolenceTrafficking as toolsOzoneReportDefsReasonViolenceTrafficking,
} from '#/lexicons/tools/ozone/report/defs'

export const DMCA_LINK = OPEN_CAMPUS_CLOSED
  ? HELP_DESK_URL
  : 'https://bsky.social/about/support/copyright'
export const SUPPORT_PAGE = OPEN_CAMPUS_CLOSED
  ? HELP_DESK_URL
  : 'https://bsky.social/about/support'
export const NCII_FORM = OPEN_CAMPUS_CLOSED
  ? HELP_DESK_URL
  : 'https://forms.bsky.app/f/ncii'

/**
 * Identifies this client as the source of a report.
 */
export const REPORT_MOD_TOOL_NAME = IS_IOS
  ? `bsky-app/ios/${applicationId}`
  : IS_ANDROID
    ? `bsky-app/android/${applicationId}`
    : IS_WEB
      ? `bsky-web/${window.location.hostname}`
      : 'bsky' // Should never occur

export const NEW_TO_OLD_REASON_MAPPING: Record<string, string> = {}

/**
 * Mapping of new (Ozone namespace) reason types to old reason types.
 *
 * Matches the mapping defined in the Ozone codebase:
 * @see https://github.com/bluesky-social/atproto/blob/4c15fb47cec26060bff2e710e95869a90c9d7fdd/packages/ozone/src/mod-service/profile.ts#L16-L64
 */
export const NEW_TO_OLD_REASONS_MAP: Record<
  tools.ozone.report.defs.ReasonType,
  com.atproto.moderation.defs.ReasonType
> = {
  [toolsOzoneReportDefsReasonAppeal.value]:
    comAtprotoModerationDefsReasonAppeal.value,
  [toolsOzoneReportDefsReasonOther.value]:
    comAtprotoModerationDefsReasonOther.value,

  [toolsOzoneReportDefsReasonViolenceAnimal.value]:
    comAtprotoModerationDefsReasonViolation.value,
  [toolsOzoneReportDefsReasonViolenceThreats.value]:
    comAtprotoModerationDefsReasonViolation.value,
  [toolsOzoneReportDefsReasonViolenceGraphicContent.value]:
    comAtprotoModerationDefsReasonViolation.value,
  [toolsOzoneReportDefsReasonViolenceGlorification.value]:
    comAtprotoModerationDefsReasonViolation.value,
  [toolsOzoneReportDefsReasonViolenceExtremistContent.value]:
    comAtprotoModerationDefsReasonViolation.value,
  [toolsOzoneReportDefsReasonViolenceTrafficking.value]:
    comAtprotoModerationDefsReasonViolation.value,
  [toolsOzoneReportDefsReasonViolenceOther.value]:
    comAtprotoModerationDefsReasonViolation.value,

  [toolsOzoneReportDefsReasonSexualAbuseContent.value]:
    comAtprotoModerationDefsReasonSexual.value,
  [toolsOzoneReportDefsReasonSexualNCII.value]:
    comAtprotoModerationDefsReasonSexual.value,
  [toolsOzoneReportDefsReasonSexualDeepfake.value]:
    comAtprotoModerationDefsReasonSexual.value,
  [toolsOzoneReportDefsReasonSexualAnimal.value]:
    comAtprotoModerationDefsReasonSexual.value,
  [toolsOzoneReportDefsReasonSexualUnlabeled.value]:
    comAtprotoModerationDefsReasonSexual.value,
  [toolsOzoneReportDefsReasonSexualOther.value]:
    comAtprotoModerationDefsReasonSexual.value,

  [toolsOzoneReportDefsReasonChildSafetyCSAM.value]:
    comAtprotoModerationDefsReasonViolation.value,
  [toolsOzoneReportDefsReasonChildSafetyGroom.value]:
    comAtprotoModerationDefsReasonViolation.value,
  [toolsOzoneReportDefsReasonChildSafetyPrivacy.value]:
    comAtprotoModerationDefsReasonViolation.value,
  [toolsOzoneReportDefsReasonChildSafetyHarassment.value]:
    comAtprotoModerationDefsReasonViolation.value,
  [toolsOzoneReportDefsReasonChildSafetyOther.value]:
    comAtprotoModerationDefsReasonViolation.value,

  [toolsOzoneReportDefsReasonHarassmentTroll.value]:
    comAtprotoModerationDefsReasonRude.value,
  [toolsOzoneReportDefsReasonHarassmentTargeted.value]:
    comAtprotoModerationDefsReasonRude.value,
  [toolsOzoneReportDefsReasonHarassmentHateSpeech.value]:
    comAtprotoModerationDefsReasonRude.value,
  [toolsOzoneReportDefsReasonHarassmentDoxxing.value]:
    comAtprotoModerationDefsReasonRude.value,
  [toolsOzoneReportDefsReasonHarassmentOther.value]:
    comAtprotoModerationDefsReasonRude.value,

  [toolsOzoneReportDefsReasonMisleadingBot.value]:
    comAtprotoModerationDefsReasonMisleading.value,
  [toolsOzoneReportDefsReasonMisleadingImpersonation.value]:
    comAtprotoModerationDefsReasonMisleading.value,
  [toolsOzoneReportDefsReasonMisleadingSpam.value]:
    comAtprotoModerationDefsReasonSpam.value,
  [toolsOzoneReportDefsReasonMisleadingScam.value]:
    comAtprotoModerationDefsReasonMisleading.value,
  [toolsOzoneReportDefsReasonMisleadingElections.value]:
    comAtprotoModerationDefsReasonMisleading.value,
  [toolsOzoneReportDefsReasonMisleadingOther.value]:
    comAtprotoModerationDefsReasonMisleading.value,

  [toolsOzoneReportDefsReasonRuleSiteSecurity.value]:
    comAtprotoModerationDefsReasonViolation.value,
  [toolsOzoneReportDefsReasonRuleProhibitedSales.value]:
    comAtprotoModerationDefsReasonViolation.value,
  [toolsOzoneReportDefsReasonRuleBanEvasion.value]:
    comAtprotoModerationDefsReasonViolation.value,
  [toolsOzoneReportDefsReasonRuleOther.value]:
    comAtprotoModerationDefsReasonViolation.value,

  [toolsOzoneReportDefsReasonSelfHarmContent.value]:
    comAtprotoModerationDefsReasonViolation.value,
  [toolsOzoneReportDefsReasonSelfHarmED.value]:
    comAtprotoModerationDefsReasonViolation.value,
  [toolsOzoneReportDefsReasonSelfHarmStunts.value]:
    comAtprotoModerationDefsReasonViolation.value,
  [toolsOzoneReportDefsReasonSelfHarmSubstances.value]:
    comAtprotoModerationDefsReasonViolation.value,
  [toolsOzoneReportDefsReasonSelfHarmOther.value]:
    comAtprotoModerationDefsReasonViolation.value,
}

/**
 * Mapping of old reason types to new (Ozone namespace) reason types.
 * @see https://github.com/bluesky-social/proposals/tree/main/0009-mod-report-granularity#backwards-compatibility
 */
export const OLD_TO_NEW_REASONS_MAP: Record<
  Exclude<
    com.atproto.moderation.defs.ReasonType,
    tools.ozone.report.defs.ReasonType
  >,
  tools.ozone.report.defs.ReasonType
> = {
  [comAtprotoModerationDefsReasonSpam.value]: [
    toolsOzoneReportDefsReasonMisleadingSpam.value,
  ],
  [comAtprotoModerationDefsReasonViolation.value]: [
    toolsOzoneReportDefsReasonRuleOther.value,
  ],
  [comAtprotoModerationDefsReasonMisleading.value]: [
    toolsOzoneReportDefsReasonMisleadingOther.value,
  ],
  [comAtprotoModerationDefsReasonSexual.value]: [
    toolsOzoneReportDefsReasonSexualUnlabeled.value,
  ],
  [comAtprotoModerationDefsReasonRude.value]: [
    toolsOzoneReportDefsReasonHarassmentOther.value,
  ],
  [comAtprotoModerationDefsReasonOther.value]: [
    toolsOzoneReportDefsReasonOther.value,
  ],
  [comAtprotoModerationDefsReasonAppeal.value]: [
    toolsOzoneReportDefsReasonAppeal.value,
  ],
}

/**
 * Set of report reasons that should optionally include additional details from
 * the reporter.
 */
export const OTHER_REPORT_REASONS: Set<tools.ozone.report.defs.ReasonType> =
  new Set([
    toolsOzoneReportDefsReasonViolenceOther.value,
    toolsOzoneReportDefsReasonSexualOther.value,
    toolsOzoneReportDefsReasonChildSafetyOther.value,
    toolsOzoneReportDefsReasonHarassmentOther.value,
    toolsOzoneReportDefsReasonMisleadingOther.value,
    toolsOzoneReportDefsReasonRuleOther.value,
    toolsOzoneReportDefsReasonSelfHarmOther.value,
    toolsOzoneReportDefsReasonOther.value,
  ])

/**
 * Set of report reasons that should only be sent to Bluesky's moderation service.
 */
export const BSKY_LABELER_ONLY_REPORT_REASONS: Set<tools.ozone.report.defs.ReasonType> =
  new Set([
    toolsOzoneReportDefsReasonChildSafetyCSAM.value,
    toolsOzoneReportDefsReasonChildSafetyGroom.value,
    toolsOzoneReportDefsReasonChildSafetyOther.value,
    toolsOzoneReportDefsReasonViolenceExtremistContent.value,
  ])

/**
 * Set of _parsed_ subject types that should only be sent to Bluesky's
 * moderation service.
 */
export const BSKY_LABELER_ONLY_SUBJECT_TYPES: Set<ParsedReportSubject['type']> =
  new Set(['convoMessage', 'convo', 'status', 'profileLink'])
