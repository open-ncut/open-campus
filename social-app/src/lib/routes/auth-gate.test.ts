import {
  buildBlockedRoutePath,
  clearPendingReturnPath,
  consumePendingReturnPath,
  getRouteAccessMode,
  GUEST_ONLY_ROUTES,
  isGuestOnlyRoute,
  isPublicInfoRoute,
  normalizeReturnPath,
  peekPendingReturnPath,
  PUBLIC_ALWAYS_ROUTES,
  PUBLIC_INFO_ROUTES,
  setPendingReturnPath,
} from '#/lib/routes/auth-gate'

describe('isPublicInfoRoute', () => {
  it('classifies public-always, guest-only, and auth-required routes accurately', () => {
    for (const routeName of [
      'Support',
      'PrivacyPolicy',
      'TermsOfService',
      'CommunityGuidelines',
      'CopyrightPolicy',
      'LegacyMigrationSettings',
    ]) {
      expect(getRouteAccessMode(routeName)).toBe('public-always')
      expect(isGuestOnlyRoute(routeName)).toBe(false)
      expect(isPublicInfoRoute(routeName)).toBe(true)
    }

    expect(getRouteAccessMode('InviteLanding')).toBe('guest-only')
    expect(isGuestOnlyRoute('InviteLanding')).toBe(true)
    expect(isPublicInfoRoute('InviteLanding')).toBe(true)

    expect(PUBLIC_ALWAYS_ROUTES.size).toBe(6)
    expect(GUEST_ONLY_ROUTES.size).toBe(1)
    expect(PUBLIC_INFO_ROUTES.size).toBe(7)
  })

  it('blocks content, auth, and unknown routes', () => {
    for (const routeName of [
      'Home',
      'Search',
      'Notifications',
      'Profile',
      'PostThread',
      'ShortLink',
      'Messages',
      'MessagesConversation',
      'Settings',
      'AccountSettings',
      'InviteCodes',
      'InviteScanner',
      'Feeds',
      'Lists',
      'Bookmarks',
      'Hashtag',
      'Topic',
      'CustomFeed',
      'StarterPack',
      'StarterPackShort',
      'Start',
      'VideoFeed',
      'NotFound',
      '',
      undefined,
    ]) {
      expect(getRouteAccessMode(routeName)).toBe('auth-required')
      expect(isGuestOnlyRoute(routeName)).toBe(false)
      expect(isPublicInfoRoute(routeName)).toBe(false)
    }
  })

  it('rejects prefix, suffix, and case traps', () => {
    for (const trap of [
      'SupportEvil',
      'Support/',
      'support',
      'PrivacyPolicy2',
      'TermsOfServiceExtra',
      'CommunityGuidelinesAdmin',
      'CopyrightPolicyEvil',
      'LegacyMigrationSettingsEvil',
      'MySupport',
    ]) {
      expect(isPublicInfoRoute(trap)).toBe(false)
    }
  })
})

describe('normalizeReturnPath and buildBlockedRoutePath', () => {
  it('preserves content deep links including query parameters', () => {
    expect(
      buildBlockedRoutePath('PostThread', {
        name: 'alice.campus.local',
        rkey: '3k123456',
      }),
    ).toBe('/profile/alice.campus.local/post/3k123456')

    expect(
      buildBlockedRoutePath('Search', {
        q: '图书馆',
        tab: 'top',
        unused: undefined,
      }),
    ).toBe('/search?q=%E5%9B%BE%E4%B9%A6%E9%A6%86&tab=top')

    expect(buildBlockedRoutePath('ShortLink', {cardId: 'Ab12Cd34'})).toBe(
      '/s/Ab12Cd34',
    )
  })

  it('returns null for Home root, public info routes, and unknown routes', () => {
    expect(buildBlockedRoutePath('Home', {})).toBeNull()
    expect(buildBlockedRoutePath('Support')).toBeNull()
    expect(buildBlockedRoutePath('PrivacyPolicy')).toBeNull()
    expect(buildBlockedRoutePath('LegacyMigrationSettings')).toBeNull()
    expect(
      buildBlockedRoutePath('InviteLanding', {code: 'OC-7K9M-2P4Q-8R3T'}),
    ).toBeNull()
    expect(buildBlockedRoutePath('NotFound')).toBeNull()
    expect(buildBlockedRoutePath(undefined)).toBeNull()
  })

  it('rejects external URLs, protocol-relative paths, and non-content paths', () => {
    expect(normalizeReturnPath('https://evil.example/profile/alice')).toBeNull()
    expect(normalizeReturnPath('//evil.example/profile/alice')).toBeNull()
    expect(normalizeReturnPath('javascript:alert(1)')).toBeNull()
    expect(normalizeReturnPath('/')).toBeNull()
    expect(normalizeReturnPath('/download')).toBeNull()
    expect(normalizeReturnPath('/support')).toBeNull()
    expect(normalizeReturnPath('/support/privacy')).toBeNull()
    expect(normalizeReturnPath('/settings/legacy-accounts')).toBeNull()
    expect(normalizeReturnPath('/invite/OC-7K9M-2P4Q-8R3T')).toBeNull()
    expect(normalizeReturnPath('/does-not-exist-xyz')).toBeNull()
  })
})

describe('pending return path store', () => {
  afterEach(() => {
    clearPendingReturnPath()
  })

  it('stores and consumes a blocked deep link once', () => {
    setPendingReturnPath('/profile/alice/post/3kabc')
    expect(peekPendingReturnPath()).toBe('/profile/alice/post/3kabc')

    expect(consumePendingReturnPath()).toBe('/profile/alice/post/3kabc')
    expect(peekPendingReturnPath()).toBeNull()
    expect(consumePendingReturnPath()).toBeNull()
  })

  it('clears the pending path on logout or when navigating back to Home', () => {
    setPendingReturnPath('/search?q=campus')
    expect(peekPendingReturnPath()).toBe('/search?q=campus')

    clearPendingReturnPath()
    expect(peekPendingReturnPath()).toBeNull()

    setPendingReturnPath('/profile/bob')
    setPendingReturnPath('/')
    expect(peekPendingReturnPath()).toBeNull()
  })
})
