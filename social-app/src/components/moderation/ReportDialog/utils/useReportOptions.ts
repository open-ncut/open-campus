import {useMemo} from 'react'
import {useLingui} from '@lingui/react/macro'

import {type tools} from '#/lexicons'
import {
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

export type ReportCategory =
  | 'childSafety'
  | 'violencePhysicalHarm'
  | 'sexualAdultContent'
  | 'harassmentHate'
  | 'misleading'
  | 'ruleBreaking'
  | 'selfHarm'
  | 'other'

export type ReportCategoryConfig = {
  key: ReportCategory
  title: string
  description: string
  options: ReportOption[]
}

export type ReportOption = {
  title: string
  reason: tools.ozone.report.defs.ReasonType
}

export function useReportOptions() {
  const {t: l} = useLingui()

  return useMemo(() => {
    const categories: Record<ReportCategory, ReportCategoryConfig> = {
      misleading: {
        key: 'misleading',
        title: l`Misleading`,
        description: l`Spam or other inauthentic behavior or deception`,
        options: [
          {
            title: l`Spam`,
            reason: toolsOzoneReportDefsReasonMisleadingSpam.value,
          },
          {
            title: l`Scam`,
            reason: toolsOzoneReportDefsReasonMisleadingScam.value,
          },
          {
            title: l`Fake account or bot`,
            reason: toolsOzoneReportDefsReasonMisleadingBot.value,
          },
          {
            title: l`Impersonation`,
            reason: toolsOzoneReportDefsReasonMisleadingImpersonation.value,
          },
          {
            title: l`False information about elections`,
            reason: toolsOzoneReportDefsReasonMisleadingElections.value,
          },
          {
            title: l`Other misleading content`,
            reason: toolsOzoneReportDefsReasonMisleadingOther.value,
          },
        ],
      },
      sexualAdultContent: {
        key: 'sexualAdultContent',
        title: l`Adult content`,
        description: l`Unlabeled, abusive, or non-consensual adult content`,
        options: [
          {
            title: l`Unlabeled adult content`,
            reason: toolsOzoneReportDefsReasonSexualUnlabeled.value,
          },
          {
            title: l`Adult sexual abuse content`,
            reason: toolsOzoneReportDefsReasonSexualAbuseContent.value,
          },
          {
            title: l`Non-consensual intimate imagery`,
            reason: toolsOzoneReportDefsReasonSexualNCII.value,
          },
          {
            title: l`Deepfake adult content`,
            reason: toolsOzoneReportDefsReasonSexualDeepfake.value,
          },
          {
            title: l`Animal sexual abuse`,
            reason: toolsOzoneReportDefsReasonSexualAnimal.value,
          },
          {
            title: l`Other sexual violence content`,
            reason: toolsOzoneReportDefsReasonSexualOther.value,
          },
        ],
      },
      harassmentHate: {
        key: 'harassmentHate',
        title: l`Harassment or hate`,
        description: l`Abusive or discriminatory behavior`,
        options: [
          {
            title: l`Trolling`,
            reason: toolsOzoneReportDefsReasonHarassmentTroll.value,
          },
          {
            title: l`Targeted harassment`,
            reason: toolsOzoneReportDefsReasonHarassmentTargeted.value,
          },
          {
            title: l`Hate speech`,
            reason: toolsOzoneReportDefsReasonHarassmentHateSpeech.value,
          },
          {
            title: l`Doxxing`,
            reason: toolsOzoneReportDefsReasonHarassmentDoxxing.value,
          },
          {
            title: l`Other harassing or hateful content`,
            reason: toolsOzoneReportDefsReasonHarassmentOther.value,
          },
        ],
      },
      violencePhysicalHarm: {
        key: 'violencePhysicalHarm',
        title: l`Violence`,
        description: l`Violent or threatening content`,
        options: [
          {
            title: l`Animal welfare`,
            reason: toolsOzoneReportDefsReasonViolenceAnimal.value,
          },
          {
            title: l`Threats or incitement`,
            reason: toolsOzoneReportDefsReasonViolenceThreats.value,
          },
          {
            title: l`Graphic violent content`,
            reason: toolsOzoneReportDefsReasonViolenceGraphicContent.value,
          },
          {
            title: l`Glorification of violence`,
            reason: toolsOzoneReportDefsReasonViolenceGlorification.value,
          },
          {
            title: l`Extremist content`,
            reason:
              toolsOzoneReportDefsReasonViolenceExtremistContent.value,
          },
          {
            title: l`Human trafficking`,
            reason: toolsOzoneReportDefsReasonViolenceTrafficking.value,
          },
          {
            title: l`Other violent content`,
            reason: toolsOzoneReportDefsReasonViolenceOther.value,
          },
        ],
      },
      childSafety: {
        key: 'childSafety',
        title: l`Child safety`,
        description: l`Harming or endangering minors`,
        options: [
          {
            title: l`Child Sexual Abuse Material (CSAM)`,
            reason: toolsOzoneReportDefsReasonChildSafetyCSAM.value,
          },
          {
            title: l`Grooming or predatory behavior`,
            reason: toolsOzoneReportDefsReasonChildSafetyGroom.value,
          },
          {
            title: l`Privacy violation of a minor`,
            reason: toolsOzoneReportDefsReasonChildSafetyPrivacy.value,
          },
          {
            title: l`Minor harassment or bullying`,
            reason: toolsOzoneReportDefsReasonChildSafetyHarassment.value,
          },
          {
            title: l`Other child safety issue`,
            reason: toolsOzoneReportDefsReasonChildSafetyOther.value,
          },
        ],
      },
      selfHarm: {
        key: 'selfHarm',
        title: l`Self-harm or dangerous behaviors`,
        description: l`Harmful or high-risk activities`,
        options: [
          {
            title: l`Content promoting or depicting self-harm`,
            reason: toolsOzoneReportDefsReasonSelfHarmContent.value,
          },
          {
            title: l`Eating disorders`,
            reason: toolsOzoneReportDefsReasonSelfHarmED.value,
          },
          {
            title: l`Dangerous challenges or activities`,
            reason: toolsOzoneReportDefsReasonSelfHarmStunts.value,
          },
          {
            title: l`Dangerous substances or drug abuse`,
            reason: toolsOzoneReportDefsReasonSelfHarmSubstances.value,
          },
          {
            title: l`Other dangerous content`,
            reason: toolsOzoneReportDefsReasonSelfHarmOther.value,
          },
        ],
      },
      ruleBreaking: {
        key: 'ruleBreaking',
        title: l`Breaking site rules`,
        description: l`Banned activities or security violations`,
        options: [
          {
            title: l`Hacking or system attacks`,
            reason: toolsOzoneReportDefsReasonRuleSiteSecurity.value,
          },
          {
            title: l`Promoting or selling prohibited items or services`,
            reason: toolsOzoneReportDefsReasonRuleProhibitedSales.value,
          },
          {
            title: l`Banned user returning`,
            reason: toolsOzoneReportDefsReasonRuleBanEvasion.value,
          },
          {
            title: l`Other network rule-breaking`,
            reason: toolsOzoneReportDefsReasonRuleOther.value,
          },
        ],
      },
      other: {
        key: 'other',
        title: l`Other`,
        description: l`An issue not included in these options`,
        options: [
          {
            title: l`Other`,
            reason: toolsOzoneReportDefsReasonOther.value,
          },
        ],
      },
    }

    return {
      categories: Object.values(categories),
      getCategory(reasonName: ReportCategory) {
        return categories[reasonName]
      },
    }
  }, [l])
}
