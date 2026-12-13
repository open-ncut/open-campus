import {type ComponentType, lazy, Suspense} from 'react'

import {type renderMessagesSplitViewLayout as RenderMessagesSplitViewLayoutFn} from '#/screens/Messages/components/splitView/MessagesSplitViewLayout'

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

export function preloadHomeScreen(): void {
  void import('#/features/followingV2/home')
}

export const HomeScreen = lazyScreen(() =>
  import('#/features/followingV2/home').then(m => m.HomeScreen),
)
export const InviteScannerScreen = lazyScreen(() =>
  import('#/features/inviteFriends').then(m => m.InviteScannerScreen),
)
export const AtmosphereScreen = lazyScreen(() =>
  import('#/screens/Atmosphere').then(m => m.AtmosphereScreen),
)
export const AtmosphereActivityListScreen = lazyScreen(() =>
  import('#/screens/Atmosphere/ActivityList').then(
    m => m.AtmosphereActivityListScreen,
  ),
)
export const BookmarksScreen = lazyScreen(() =>
  import('#/screens/Bookmarks').then(m => m.BookmarksScreen),
)
export const CustomFeedScreen = lazyScreen(() =>
  import('#/screens/CustomFeed').then(m => m.CustomFeedScreen),
)
export const CustomFeedLikedByScreen = lazyScreen(() =>
  import('#/screens/CustomFeed/CustomFeedLikedBy').then(
    m => m.CustomFeedLikedByScreen,
  ),
)
export const SharedPreferencesTesterScreen = lazyScreen(() =>
  import('#/screens/E2E/SharedPreferencesTesterScreen').then(
    m => m.SharedPreferencesTesterScreen,
  ),
)
export const FindContactsFlowScreen = lazyScreen(() =>
  import('#/screens/FindContactsFlowScreen').then(
    m => m.FindContactsFlowScreen,
  ),
)
export const HashtagScreen = lazyScreen(() =>
  import('#/screens/Hashtag').then(m => m.default),
)
export const InviteCodesScreen = lazyScreen(() =>
  import('#/screens/InviteCodes').then(m => m.InviteCodesScreen),
)
export const InviteLandingScreen = lazyScreen(() =>
  import('#/screens/InviteLanding').then(m => m.InviteLandingScreen),
)
export const LogScreen = lazyScreen(() =>
  import('#/screens/Log').then(m => m.LogScreen),
)
export const MessagesScreen = lazyScreen(() =>
  import('#/screens/Messages/ChatList').then(m => m.MessagesScreen),
)

type MessagesLayoutProps = Parameters<typeof RenderMessagesSplitViewLayoutFn>[0]

const LazyMessagesSplitViewLayout = lazy(async () => {
  const mod = await import(
    '#/screens/Messages/components/splitView/MessagesSplitViewLayout'
  )
  return {default: mod.renderMessagesSplitViewLayout}
})

export function renderMessagesSplitViewLayout(props: MessagesLayoutProps) {
  return (
    <Suspense fallback={props.children}>
      <LazyMessagesSplitViewLayout {...props} />
    </Suspense>
  )
}

export const MessagesConversationScreen = lazyScreen(() =>
  import('#/screens/Messages/Conversation').then(
    m => m.MessagesConversationScreen,
  ),
)
export const MessagesConversationSettingsScreen = lazyScreen(() =>
  import('#/screens/Messages/ConversationSettings').then(
    m => m.MessagesConversationSettingsScreen,
  ),
)
export const MessagesInboxScreen = lazyScreen(() =>
  import('#/screens/Messages/Inbox').then(m => m.MessagesInboxScreen),
)
export const MessagesJoinRequestsScreen = lazyScreen(() =>
  import('#/screens/Messages/JoinRequests').then(
    m => m.MessagesJoinRequestsScreen,
  ),
)
export const MessagesSettingsScreen = lazyScreen(() =>
  import('#/screens/Messages/Settings').then(m => m.MessagesSettingsScreen),
)
export const ModerationScreen = lazyScreen(() =>
  import('#/screens/Moderation').then(m => m.ModerationScreen),
)
export const ModerationVerificationSettings = lazyScreen(() =>
  import('#/screens/Moderation/VerificationSettings').then(m => m.Screen),
)
export const ModerationInboxScreen = lazyScreen(() =>
  import('#/screens/ModerationInbox').then(m => m.ModerationInboxScreen),
)
export const ModerationInboxNoticeDetailsScreen = lazyScreen(() =>
  import('#/screens/ModerationInbox/Notice').then(
    m => m.ModerationInboxNoticeDetailsScreen,
  ),
)
export const ModerationInboxReportDetailsScreen = lazyScreen(() =>
  import('#/screens/ModerationInbox/Report').then(
    m => m.ModerationInboxReportDetailsScreen,
  ),
)
export const ModerationInboxSettingsScreen = lazyScreen(() =>
  import('#/screens/ModerationInbox/Settings').then(
    m => m.ModerationInboxSettingsScreen,
  ),
)
export const ModerationInteractionSettings = lazyScreen(() =>
  import('#/screens/ModerationInteractionSettings').then(m => m.Screen),
)
export const NotificationsScreen = lazyScreen(() =>
  import('#/screens/Notifications').then(m => m.NotificationsScreen),
)
export const NotificationsActivityListScreen = lazyScreen(() =>
  import('#/screens/Notifications/ActivityList').then(
    m => m.NotificationsActivityListScreen,
  ),
)
export const Onboarding = lazyScreen(() =>
  import('#/screens/Onboarding').then(m => m.Onboarding),
)
export const PostLikedByScreen = lazyScreen(() =>
  import('#/screens/Post/PostLikedBy').then(m => m.PostLikedByScreen),
)
export const PostQuotesScreen = lazyScreen(() =>
  import('#/screens/Post/PostQuotes').then(m => m.PostQuotesScreen),
)
export const PostRepostedByScreen = lazyScreen(() =>
  import('#/screens/Post/PostRepostedBy').then(m => m.PostRepostedByScreen),
)
export const ProfileKnownFollowersScreen = lazyScreen(() =>
  import('#/screens/Profile/KnownFollowers').then(
    m => m.ProfileKnownFollowersScreen,
  ),
)
export const ProfileFollowersScreen = lazyScreen(() =>
  import('#/screens/Profile/ProfileFollowers').then(
    m => m.ProfileFollowersScreen,
  ),
)
export const ProfileFollowsScreen = lazyScreen(() =>
  import('#/screens/Profile/ProfileFollows').then(m => m.ProfileFollowsScreen),
)
export const ProfileLabelerLikedByScreen = lazyScreen(() =>
  import('#/screens/Profile/ProfileLabelerLikedBy').then(
    m => m.ProfileLabelerLikedByScreen,
  ),
)
export const ProfileSearchScreen = lazyScreen(() =>
  import('#/screens/Profile/ProfileSearch').then(m => m.ProfileSearchScreen),
)
export const ProfileListScreen = lazyScreen(() =>
  import('#/screens/ProfileList').then(m => m.ProfileListScreen),
)
export const SavedFeeds = lazyScreen(() =>
  import('#/screens/SavedFeeds').then(m => m.SavedFeeds),
)
export const SearchScreen = lazyScreen(() =>
  import('#/screens/Search').then(m => m.SearchScreen),
)
export const AboutSettingsScreen = lazyScreen(() =>
  import('#/screens/Settings/AboutSettings').then(m => m.AboutSettingsScreen),
)
export const AccessibilitySettingsScreen = lazyScreen(() =>
  import('#/screens/Settings/AccessibilitySettings').then(
    m => m.AccessibilitySettingsScreen,
  ),
)
export const AccountSettingsScreen = lazyScreen(() =>
  import('#/screens/Settings/AccountSettings').then(
    m => m.AccountSettingsScreen,
  ),
)
export const ActivityPrivacySettingsScreen = lazyScreen(() =>
  import('#/screens/Settings/ActivityPrivacySettings').then(
    m => m.ActivityPrivacySettingsScreen,
  ),
)
export const AppearanceSettingsScreen = lazyScreen(() =>
  import('#/screens/Settings/AppearanceSettings').then(
    m => m.AppearanceSettingsScreen,
  ),
)
export const AppIconSettingsScreen = lazyScreen(() =>
  import('#/screens/Settings/AppIconSettings').then(
    m => m.AppIconSettingsScreen,
  ),
)
export const AppPasswordsScreen = lazyScreen(() =>
  import('#/screens/Settings/AppPasswords').then(m => m.AppPasswordsScreen),
)
export const AutomationLabelSettingsScreen = lazyScreen(() =>
  import('#/screens/Settings/AutomationLabelSettings').then(
    m => m.AutomationLabelSettingsScreen,
  ),
)
export const BetaFeaturesSettingsScreen = lazyScreen(() =>
  import('#/screens/Settings/BetaFeaturesSettings').then(
    m => m.BetaFeaturesSettingsScreen,
  ),
)
export const ContentAndMediaSettingsScreen = lazyScreen(() =>
  import('#/screens/Settings/ContentAndMediaSettings').then(
    m => m.ContentAndMediaSettingsScreen,
  ),
)
export const ContentFiltersSettingsScreen = lazyScreen(() =>
  import('#/screens/Settings/ContentFilters').then(
    m => m.ContentFiltersSettingsScreen,
  ),
)
export const FindContactsSettingsScreen = lazyScreen(() =>
  import('#/screens/Settings/FindContactsSettings').then(
    m => m.FindContactsSettingsScreen,
  ),
)
export const FollowingFeedPreferencesScreen = lazyScreen(() =>
  import('#/screens/Settings/FollowingFeedPreferences').then(
    m => m.FollowingFeedPreferencesScreen,
  ),
)
export const InterestsSettingsScreen = lazyScreen(() =>
  import('#/screens/Settings/InterestsSettings').then(
    m => m.InterestsSettingsScreen,
  ),
)
export const LanguageSettingsScreen = lazyScreen(() =>
  import('#/screens/Settings/LanguageSettings').then(
    m => m.LanguageSettingsScreen,
  ),
)
export const LegacyMigrationSettingsScreen = lazyScreen(() =>
  import('#/screens/Settings/LegacyMigrationSettings').then(
    m => m.LegacyMigrationSettingsScreen,
  ),
)
export const LegacyNotificationSettingsScreen = lazyScreen(() =>
  import('#/screens/Settings/LegacyNotificationSettings').then(
    m => m.LegacyNotificationSettingsScreen,
  ),
)
export const NotificationSettingsScreen = lazyScreen(() =>
  import('#/screens/Settings/NotificationSettings').then(
    m => m.NotificationSettingsScreen,
  ),
)
export const ActivityNotificationSettingsScreen = lazyScreen(() =>
  import(
    '#/screens/Settings/NotificationSettings/ActivityNotificationSettings'
  ).then(m => m.ActivityNotificationSettingsScreen),
)
export const PrivacyAndSecuritySettingsScreen = lazyScreen(() =>
  import('#/screens/Settings/PrivacyAndSecuritySettings').then(
    m => m.PrivacyAndSecuritySettingsScreen,
  ),
)
export const SettingsScreen = lazyScreen(() =>
  import('#/screens/Settings/Settings').then(m => m.SettingsScreen),
)
export const ThreadPreferencesScreen = lazyScreen(() =>
  import('#/screens/Settings/ThreadPreferences').then(
    m => m.ThreadPreferencesScreen,
  ),
)
export const ShortLinkScreen = lazyScreen(() =>
  import('#/screens/ShortLink').then(m => m.ShortLinkScreen),
)
export const SignupQueued = lazyScreen(() =>
  import('#/screens/SignupQueued').then(m => m.SignupQueued),
)
export const StarterPackScreen = lazyScreen(() =>
  import('#/screens/StarterPack/StarterPackScreen').then(
    m => m.StarterPackScreen,
  ),
)
export const StarterPackScreenShort = lazyScreen(() =>
  import('#/screens/StarterPack/StarterPackScreen').then(
    m => m.StarterPackScreenShort,
  ),
)
export const Wizard = lazyScreen(() =>
  import('#/screens/StarterPack/Wizard').then(m => m.Wizard),
)
export const TopicScreen = lazyScreen(() =>
  import('#/screens/Topic').then(m => m.default),
)
export const VideoFeed = lazyScreen(() =>
  import('#/screens/VideoFeed').then(m => m.VideoFeed),
)
export const CommunityGuidelinesScreen = lazyScreen(() =>
  import('#/view/screens/CommunityGuidelines').then(
    m => m.CommunityGuidelinesScreen,
  ),
)
export const CopyrightPolicyScreen = lazyScreen(() =>
  import('#/view/screens/CopyrightPolicy').then(m => m.CopyrightPolicyScreen),
)
export const DebugModScreen = lazyScreen(() =>
  import('#/view/screens/DebugMod').then(m => m.DebugModScreen),
)
export const FeedsScreen = lazyScreen(() =>
  import('#/view/screens/Feeds').then(m => m.FeedsScreen),
)
export const ListsScreen = lazyScreen(() =>
  import('#/view/screens/Lists').then(m => m.ListsScreen),
)
export const ModerationBlockedAccounts = lazyScreen(() =>
  import('#/view/screens/ModerationBlockedAccounts').then(
    m => m.ModerationBlockedAccounts,
  ),
)
export const ModerationModlistsScreen = lazyScreen(() =>
  import('#/view/screens/ModerationModlists').then(
    m => m.ModerationModlistsScreen,
  ),
)
export const ModerationMutedAccounts = lazyScreen(() =>
  import('#/view/screens/ModerationMutedAccounts').then(
    m => m.ModerationMutedAccounts,
  ),
)
export const NotFoundScreen = lazyScreen(() =>
  import('#/view/screens/NotFound').then(m => m.NotFoundScreen),
)
export const PostThreadScreen = lazyScreen(() =>
  import('#/view/screens/PostThread').then(m => m.PostThreadScreen),
)
export const PrivacyPolicyScreen = lazyScreen(() =>
  import('#/view/screens/PrivacyPolicy').then(m => m.PrivacyPolicyScreen),
)
export const ProfileScreen = lazyScreen(() =>
  import('#/view/screens/Profile').then(m => m.ProfileScreen),
)
export const StorybookScreen = lazyScreen(() =>
  import('#/view/screens/Storybook').then(m => m.StorybookScreen),
)
export const SupportScreen = lazyScreen(() =>
  import('#/view/screens/Support').then(m => m.SupportScreen),
)
export const TermsOfServiceScreen = lazyScreen(() =>
  import('#/view/screens/TermsOfService').then(m => m.TermsOfServiceScreen),
)
