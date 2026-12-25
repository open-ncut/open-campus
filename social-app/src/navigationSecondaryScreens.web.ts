const loadMessages = () => import('#/screens/Messages/lazy.web')
const loadModerationInbox = () => import('#/screens/ModerationInbox/lazy.web')
const loadNotifications = () => import('#/screens/Notifications/lazy.web')
const loadSearch = () => import('#/screens/Search/lazy.web')
const loadStarterPack = () => import('#/screens/StarterPack/StarterPackScreen')

export const loadInviteScannerScreen = () =>
  import('#/features/inviteFriends').then(m => m.InviteScannerScreen)
export const loadAtmosphereScreen = () =>
  import('#/screens/Atmosphere').then(m => m.AtmosphereScreen)
export const loadAtmosphereActivityListScreen = () =>
  import('#/screens/Atmosphere/ActivityList').then(
    m => m.AtmosphereActivityListScreen,
  )
export const loadBookmarksScreen = () =>
  import('#/screens/Bookmarks').then(m => m.BookmarksScreen)
export const loadCustomFeedScreen = () =>
  import('#/screens/CustomFeed').then(m => m.CustomFeedScreen)
export const loadCustomFeedLikedByScreen = () =>
  import('#/screens/CustomFeed/CustomFeedLikedBy').then(
    m => m.CustomFeedLikedByScreen,
  )
export const loadSharedPreferencesTesterScreen = () =>
  import('#/screens/E2E/SharedPreferencesTesterScreen').then(
    m => m.SharedPreferencesTesterScreen,
  )
export const loadFindContactsFlowScreen = () =>
  import('#/screens/FindContactsFlowScreen').then(m => m.FindContactsFlowScreen)
export const loadHashtagScreen = () =>
  import('#/screens/Hashtag').then(m => m.default)
export const loadInviteCodesScreen = () =>
  import('#/screens/InviteCodes').then(m => m.InviteCodesScreen)
export const loadInviteLandingScreen = () =>
  import('#/screens/InviteLanding').then(m => m.InviteLandingScreen)
export const loadLogScreen = () => import('#/screens/Log').then(m => m.LogScreen)
export const loadMessagesScreen = () => loadMessages().then(m => m.MessagesScreen)
export const loadMessagesSplitViewLayout = () =>
  loadMessages().then(m => m.renderMessagesSplitViewLayout)
export const loadMessagesConversationScreen = () =>
  loadMessages().then(m => m.MessagesConversationScreen)
export const loadMessagesConversationSettingsScreen = () =>
  loadMessages().then(m => m.MessagesConversationSettingsScreen)
export const loadMessagesInboxScreen = () =>
  loadMessages().then(m => m.MessagesInboxScreen)
export const loadMessagesJoinRequestsScreen = () =>
  loadMessages().then(m => m.MessagesJoinRequestsScreen)
export const loadMessagesSettingsScreen = () =>
  loadMessages().then(m => m.MessagesSettingsScreen)
export const loadModerationScreen = () =>
  import('#/screens/Moderation').then(m => m.ModerationScreen)
export const loadModerationVerificationSettings = () =>
  import('#/screens/Moderation/VerificationSettings').then(m => m.Screen)
export const loadModerationInboxScreen = () =>
  loadModerationInbox().then(m => m.ModerationInboxScreen)
export const loadModerationInboxNoticeDetailsScreen = () =>
  loadModerationInbox().then(m => m.ModerationInboxNoticeDetailsScreen)
export const loadModerationInboxReportDetailsScreen = () =>
  loadModerationInbox().then(m => m.ModerationInboxReportDetailsScreen)
export const loadModerationInboxSettingsScreen = () =>
  loadModerationInbox().then(m => m.ModerationInboxSettingsScreen)
export const loadModerationInteractionSettings = () =>
  import('#/screens/ModerationInteractionSettings').then(m => m.Screen)
export const loadNotificationsScreen = () =>
  loadNotifications().then(m => m.NotificationsScreen)
export const loadNotificationsActivityListScreen = () =>
  loadNotifications().then(m => m.NotificationsActivityListScreen)
export const loadOnboarding = () =>
  import('#/screens/Onboarding').then(m => m.Onboarding)
export const loadPostLikedByScreen = () =>
  import('#/screens/Post/PostLikedBy').then(m => m.PostLikedByScreen)
export const loadPostQuotesScreen = () =>
  import('#/screens/Post/PostQuotes').then(m => m.PostQuotesScreen)
export const loadPostRepostedByScreen = () =>
  import('#/screens/Post/PostRepostedBy').then(m => m.PostRepostedByScreen)
export const loadProfileKnownFollowersScreen = () =>
  import('#/screens/Profile/KnownFollowers').then(
    m => m.ProfileKnownFollowersScreen,
  )
export const loadProfileFollowersScreen = () =>
  import('#/screens/Profile/ProfileFollowers').then(
    m => m.ProfileFollowersScreen,
  )
export const loadProfileFollowsScreen = () =>
  import('#/screens/Profile/ProfileFollows').then(m => m.ProfileFollowsScreen)
export const loadProfileLabelerLikedByScreen = () =>
  import('#/screens/Profile/ProfileLabelerLikedBy').then(
    m => m.ProfileLabelerLikedByScreen,
  )
export const loadProfileSearchScreen = () =>
  loadSearch().then(m => m.ProfileSearchScreen)
export const loadProfileListScreen = () =>
  import('#/screens/ProfileList').then(m => m.ProfileListScreen)
export const loadSavedFeeds = () =>
  import('#/screens/SavedFeeds').then(m => m.SavedFeeds)
export const loadSearchScreen = () => loadSearch().then(m => m.SearchScreen)
export const loadAboutSettingsScreen = () =>
  import('#/screens/Settings/AboutSettings').then(m => m.AboutSettingsScreen)
export const loadAccessibilitySettingsScreen = () =>
  import('#/screens/Settings/AccessibilitySettings').then(
    m => m.AccessibilitySettingsScreen,
  )
export const loadAccountSettingsScreen = () =>
  import('#/screens/Settings/AccountSettings').then(
    m => m.AccountSettingsScreen,
  )
export const loadActivityPrivacySettingsScreen = () =>
  import('#/screens/Settings/ActivityPrivacySettings').then(
    m => m.ActivityPrivacySettingsScreen,
  )
export const loadAppearanceSettingsScreen = () =>
  import('#/screens/Settings/AppearanceSettings').then(
    m => m.AppearanceSettingsScreen,
  )
export const loadAppIconSettingsScreen = () =>
  import('#/screens/Settings/AppIconSettings').then(
    m => m.AppIconSettingsScreen,
  )
export const loadAppPasswordsScreen = () =>
  import('#/screens/Settings/AppPasswords').then(m => m.AppPasswordsScreen)
export const loadAutomationLabelSettingsScreen = () =>
  import('#/screens/Settings/AutomationLabelSettings').then(
    m => m.AutomationLabelSettingsScreen,
  )
export const loadBetaFeaturesSettingsScreen = () =>
  import('#/screens/Settings/BetaFeaturesSettings').then(
    m => m.BetaFeaturesSettingsScreen,
  )
export const loadContentAndMediaSettingsScreen = () =>
  import('#/screens/Settings/ContentAndMediaSettings').then(
    m => m.ContentAndMediaSettingsScreen,
  )
export const loadContentFiltersSettingsScreen = () =>
  import('#/screens/Settings/ContentFilters').then(
    m => m.ContentFiltersSettingsScreen,
  )
export const loadFindContactsSettingsScreen = () =>
  import('#/screens/Settings/FindContactsSettings').then(
    m => m.FindContactsSettingsScreen,
  )
export const loadFollowingFeedPreferencesScreen = () =>
  import('#/screens/Settings/FollowingFeedPreferences').then(
    m => m.FollowingFeedPreferencesScreen,
  )
export const loadInterestsSettingsScreen = () =>
  import('#/screens/Settings/InterestsSettings').then(
    m => m.InterestsSettingsScreen,
  )
export const loadLanguageSettingsScreen = () =>
  import('#/screens/Settings/LanguageSettings').then(
    m => m.LanguageSettingsScreen,
  )
export const loadLegacyMigrationSettingsScreen = () =>
  import('#/screens/Settings/LegacyMigrationSettings').then(
    m => m.LegacyMigrationSettingsScreen,
  )
export const loadLegacyNotificationSettingsScreen = () =>
  import('#/screens/Settings/LegacyNotificationSettings').then(
    m => m.LegacyNotificationSettingsScreen,
  )
export const loadNotificationSettingsScreen = () =>
  import('#/screens/Settings/NotificationSettings').then(
    m => m.NotificationSettingsScreen,
  )
export const loadActivityNotificationSettingsScreen = () =>
  import('#/screens/Settings/NotificationSettings/ActivityNotificationSettings').then(
    m => m.ActivityNotificationSettingsScreen,
  )
export const loadPrivacyAndSecuritySettingsScreen = () =>
  import('#/screens/Settings/PrivacyAndSecuritySettings').then(
    m => m.PrivacyAndSecuritySettingsScreen,
  )
export const loadSettingsScreen = () =>
  import('#/screens/Settings/Settings').then(m => m.SettingsScreen)
export const loadThreadPreferencesScreen = () =>
  import('#/screens/Settings/ThreadPreferences').then(
    m => m.ThreadPreferencesScreen,
  )
export const loadShortLinkScreen = () =>
  import('#/screens/ShortLink').then(m => m.ShortLinkScreen)
export const loadSignupQueued = () =>
  import('#/screens/SignupQueued').then(m => m.SignupQueued)
export const loadStarterPackScreen = () =>
  loadStarterPack().then(m => m.StarterPackScreen)
export const loadStarterPackScreenShort = () =>
  loadStarterPack().then(m => m.StarterPackScreenShort)
export const loadWizard = () =>
  import('#/screens/StarterPack/Wizard').then(m => m.Wizard)
export const loadTopicScreen = () =>
  import('#/screens/Topic').then(m => m.default)
export const loadVideoFeed = () =>
  import('#/screens/VideoFeed').then(m => m.VideoFeed)
export const loadCommunityGuidelinesScreen = () =>
  import('#/view/screens/CommunityGuidelines').then(
    m => m.CommunityGuidelinesScreen,
  )
export const loadCopyrightPolicyScreen = () =>
  import('#/view/screens/CopyrightPolicy').then(m => m.CopyrightPolicyScreen)
export const loadDebugModScreen = () =>
  import('#/view/screens/DebugMod').then(m => m.DebugModScreen)
export const loadFeedsScreen = () =>
  import('#/view/screens/Feeds').then(m => m.FeedsScreen)
export const loadListsScreen = () =>
  import('#/view/screens/Lists').then(m => m.ListsScreen)
export const loadModerationBlockedAccounts = () =>
  import('#/view/screens/ModerationBlockedAccounts').then(
    m => m.ModerationBlockedAccounts,
  )
export const loadModerationModlistsScreen = () =>
  import('#/view/screens/ModerationModlists').then(
    m => m.ModerationModlistsScreen,
  )
export const loadModerationMutedAccounts = () =>
  import('#/view/screens/ModerationMutedAccounts').then(
    m => m.ModerationMutedAccounts,
  )
export const loadNotFoundScreen = () =>
  import('#/view/screens/NotFound').then(m => m.NotFoundScreen)
export const loadPostThreadScreen = () =>
  import('#/view/screens/PostThread').then(m => m.PostThreadScreen)
export const loadPrivacyPolicyScreen = () =>
  import('#/view/screens/PrivacyPolicy').then(m => m.PrivacyPolicyScreen)
export const loadProfileScreen = () =>
  import('#/view/screens/Profile').then(m => m.ProfileScreen)
export const loadStorybookScreen = () =>
  import('#/view/screens/Storybook').then(m => m.StorybookScreen)
export const loadSupportScreen = () =>
  import('#/view/screens/Support').then(m => m.SupportScreen)
export const loadTermsOfServiceScreen = () =>
  import('#/view/screens/TermsOfService').then(m => m.TermsOfServiceScreen)
