import {type ComponentType, lazy, Suspense} from 'react'

import {type renderMessagesSplitViewLayout as RenderMessagesSplitViewLayoutFn} from '#/screens/Messages/components/splitView/MessagesSplitViewLayout'
import type * as SecondaryScreensModule from './navigationSecondaryScreens.web'

function lazyScreen<P extends object>(
  loader: () => Promise<ComponentType<P>>,
): ComponentType<P> {
  const LazyComp = lazy(async () => ({
    default: await loader(),
  }))
  return function LazyRouteScreen(props: P) {
    return (
      <Suspense fallback={null}>
        <LazyComp {...props} />
      </Suspense>
    )
  }
}

let secondaryPromise: Promise<typeof SecondaryScreensModule> | null = null

function loadSecondary() {
  return (secondaryPromise ??= import('./navigationSecondaryScreens.web'))
}

export function preloadHomeScreen(): void {
  void import('#/features/followingV2/home')
}

export const HomeScreen = lazyScreen(() =>
  import('#/features/followingV2/home').then(m => m.HomeScreen),
)
export const InviteScannerScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadInviteScannerScreen()),
)
export const AtmosphereScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadAtmosphereScreen()),
)
export const AtmosphereActivityListScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadAtmosphereActivityListScreen()),
)
export const BookmarksScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadBookmarksScreen()),
)
export const CustomFeedScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadCustomFeedScreen()),
)
export const CustomFeedLikedByScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadCustomFeedLikedByScreen()),
)
export const SharedPreferencesTesterScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadSharedPreferencesTesterScreen()),
)
export const FindContactsFlowScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadFindContactsFlowScreen()),
)
export const HashtagScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadHashtagScreen()),
)
export const InviteCodesScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadInviteCodesScreen()),
)
export const InviteLandingScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadInviteLandingScreen()),
)
export const LogScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadLogScreen()),
)
export const MessagesScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadMessagesScreen()),
)

type MessagesLayoutProps = Parameters<typeof RenderMessagesSplitViewLayoutFn>[0]

const LazyMessagesSplitViewLayout = lazy(async () => {
  const secondary = await loadSecondary()
  const render = await secondary.loadMessagesSplitViewLayout()
  return {default: render}
})

export function renderMessagesSplitViewLayout(props: MessagesLayoutProps) {
  return (
    <Suspense fallback={props.children}>
      <LazyMessagesSplitViewLayout {...props} />
    </Suspense>
  )
}

export const MessagesConversationScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadMessagesConversationScreen()),
)
export const MessagesConversationSettingsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadMessagesConversationSettingsScreen()),
)
export const MessagesInboxScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadMessagesInboxScreen()),
)
export const MessagesJoinRequestsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadMessagesJoinRequestsScreen()),
)
export const MessagesSettingsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadMessagesSettingsScreen()),
)
export const ModerationScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadModerationScreen()),
)
export const ModerationVerificationSettings = lazyScreen(() =>
  loadSecondary().then(m => m.loadModerationVerificationSettings()),
)
export const ModerationInboxScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadModerationInboxScreen()),
)
export const ModerationInboxNoticeDetailsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadModerationInboxNoticeDetailsScreen()),
)
export const ModerationInboxReportDetailsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadModerationInboxReportDetailsScreen()),
)
export const ModerationInboxSettingsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadModerationInboxSettingsScreen()),
)
export const ModerationInteractionSettings = lazyScreen(() =>
  loadSecondary().then(m => m.loadModerationInteractionSettings()),
)
export const NotificationsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadNotificationsScreen()),
)
export const NotificationsActivityListScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadNotificationsActivityListScreen()),
)
export const Onboarding = lazyScreen(() =>
  loadSecondary().then(m => m.loadOnboarding()),
)
export const PostLikedByScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadPostLikedByScreen()),
)
export const PostQuotesScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadPostQuotesScreen()),
)
export const PostRepostedByScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadPostRepostedByScreen()),
)
export const ProfileKnownFollowersScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadProfileKnownFollowersScreen()),
)
export const ProfileFollowersScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadProfileFollowersScreen()),
)
export const ProfileFollowsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadProfileFollowsScreen()),
)
export const ProfileLabelerLikedByScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadProfileLabelerLikedByScreen()),
)
export const ProfileSearchScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadProfileSearchScreen()),
)
export const ProfileListScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadProfileListScreen()),
)
export const SavedFeeds = lazyScreen(() =>
  loadSecondary().then(m => m.loadSavedFeeds()),
)
export const SearchScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadSearchScreen()),
)
export const AboutSettingsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadAboutSettingsScreen()),
)
export const AccessibilitySettingsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadAccessibilitySettingsScreen()),
)
export const AccountSettingsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadAccountSettingsScreen()),
)
export const ActivityPrivacySettingsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadActivityPrivacySettingsScreen()),
)
export const AppearanceSettingsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadAppearanceSettingsScreen()),
)
export const AppIconSettingsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadAppIconSettingsScreen()),
)
export const AppPasswordsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadAppPasswordsScreen()),
)
export const AutomationLabelSettingsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadAutomationLabelSettingsScreen()),
)
export const BetaFeaturesSettingsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadBetaFeaturesSettingsScreen()),
)
export const ContentAndMediaSettingsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadContentAndMediaSettingsScreen()),
)
export const ContentFiltersSettingsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadContentFiltersSettingsScreen()),
)
export const FindContactsSettingsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadFindContactsSettingsScreen()),
)
export const FollowingFeedPreferencesScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadFollowingFeedPreferencesScreen()),
)
export const InterestsSettingsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadInterestsSettingsScreen()),
)
export const LanguageSettingsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadLanguageSettingsScreen()),
)
export const LegacyMigrationSettingsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadLegacyMigrationSettingsScreen()),
)
export const LegacyNotificationSettingsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadLegacyNotificationSettingsScreen()),
)
export const NotificationSettingsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadNotificationSettingsScreen()),
)
export const ActivityNotificationSettingsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadActivityNotificationSettingsScreen()),
)
export const PrivacyAndSecuritySettingsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadPrivacyAndSecuritySettingsScreen()),
)
export const SettingsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadSettingsScreen()),
)
export const ThreadPreferencesScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadThreadPreferencesScreen()),
)
export const ShortLinkScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadShortLinkScreen()),
)
export const SignupQueued = lazyScreen(() =>
  loadSecondary().then(m => m.loadSignupQueued()),
)
export const StarterPackScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadStarterPackScreen()),
)
export const StarterPackScreenShort = lazyScreen(() =>
  loadSecondary().then(m => m.loadStarterPackScreenShort()),
)
export const Wizard = lazyScreen(() =>
  loadSecondary().then(m => m.loadWizard()),
)
export const TopicScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadTopicScreen()),
)
export const VideoFeed = lazyScreen(() =>
  loadSecondary().then(m => m.loadVideoFeed()),
)
export const CommunityGuidelinesScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadCommunityGuidelinesScreen()),
)
export const CopyrightPolicyScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadCopyrightPolicyScreen()),
)
export const DebugModScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadDebugModScreen()),
)
export const FeedsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadFeedsScreen()),
)
export const ListsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadListsScreen()),
)
export const ModerationBlockedAccounts = lazyScreen(() =>
  loadSecondary().then(m => m.loadModerationBlockedAccounts()),
)
export const ModerationModlistsScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadModerationModlistsScreen()),
)
export const ModerationMutedAccounts = lazyScreen(() =>
  loadSecondary().then(m => m.loadModerationMutedAccounts()),
)
export const NotFoundScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadNotFoundScreen()),
)
export const PostThreadScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadPostThreadScreen()),
)
export const PrivacyPolicyScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadPrivacyPolicyScreen()),
)
export const ProfileScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadProfileScreen()),
)
export const StorybookScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadStorybookScreen()),
)
export const SupportScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadSupportScreen()),
)
export const TermsOfServiceScreen = lazyScreen(() =>
  loadSecondary().then(m => m.loadTermsOfServiceScreen()),
)
