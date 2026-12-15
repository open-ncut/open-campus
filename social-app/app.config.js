// @ts-check
const fs = require('fs')
const path = require('path')
const pkg = require('./package.json')
const {getNativeQueries} = require('./src/components/ShareDialog/catalog.ts')
const {resolveOpenCampusClosed} = require('./src/env/openCampusClosed')

/**
 * @param {import('@expo/config-types').ExpoConfig} _config
 * @returns {{ expo: import('@expo/config-types').ExpoConfig }}
 */
module.exports = function (_config) {
  /**
   * App version number. Should be incremented as part of a release cycle.
   */
  const VERSION = pkg.version

  /**
   * Uses built-in Expo env vars
   *
   * @see https://docs.expo.dev/build-reference/variables/#built-in-environment-variables
   */
  const PLATFORM = process.env.EAS_BUILD_PLATFORM ?? 'web'

  const IS_TESTFLIGHT = process.env.EXPO_PUBLIC_ENV === 'testflight'
  const IS_PRODUCTION = process.env.EXPO_PUBLIC_ENV === 'production'
  const IS_E2E = process.env.EXPO_PUBLIC_ENV === 'e2e'
  const IS_DEV = !IS_TESTFLIGHT && !IS_PRODUCTION

  const openCampusClosed = resolveOpenCampusClosed({
    envValue: process.env.EXPO_PUBLIC_OPEN_CAMPUS_CLOSED,
    isReleaseBuild: IS_PRODUCTION || IS_TESTFLIGHT,
    strict: true,
  })
  const openCampusService = process.env.EXPO_PUBLIC_OPEN_CAMPUS_SERVICE
  const openCampusUrl =
    openCampusClosed && openCampusService
      ? new URL(openCampusService)
      : undefined
  const campusLinkHost =
    openCampusUrl?.protocol === 'https:' && !openCampusUrl.port
      ? openCampusUrl.hostname
      : undefined

  const ASSOCIATED_DOMAINS = [
    // Closed builds must not claim Bluesky's universal links or password
    // autofill domains. Only the configured campus host is associated.
    ...(openCampusClosed
      ? []
      : [
          'applinks:bsky.app',
          'applinks:staging.bsky.app',
          'appclips:bsky.app',
          'appclips:go.bsky.app', // Allows App Clip to work when scanning QR codes
          // Password AutoFill offers credentials saved for either site
          // (bsky.social is the account host).
          'webcredentials:bsky.app',
          'webcredentials:bsky.social',
        ]),
    ...(campusLinkHost ? [`applinks:${campusLinkHost}`] : []),
    // When testing local services, enter an ngrok (et al) domain here. It must use a standard HTTP/HTTPS port.
    ...(IS_DEV || IS_TESTFLIGHT ? [] : []),
  ]

  /*
   * EXPO_PUBLIC_ENV is also an EAS environment secret, which wins over a build
   * profile's env, so profiles opt out of OTA updates with their own flag. A
   * dev client with updates on rejects unsigned manifests from a local Metro.
   *
   * Closed builds opt into self-hosted OTA when the campus code-signing
   * certificate is present (generated via `scripts/ota/generate-keys.sh`) and
   * an updates URL is configured or derived from EXPO_PUBLIC_OPEN_CAMPUS_SERVICE.
   */
  const openCampusRuntimeVersion =
    process.env.OPEN_CAMPUS_RUNTIME_VERSION || 'oc-1'
  const openCampusOtaChannel =
    process.env.OPEN_CAMPUS_OTA_CHANNEL ||
    (IS_TESTFLIGHT ? 'testflight' : 'production')
  const openCampusOtaCert =
    process.env.OPEN_CAMPUS_OTA_CERT ||
    './code-signing/open-campus-certificate.pem'
  const openCampusOtaCertExists = fs.existsSync(
    path.resolve(__dirname, openCampusOtaCert),
  )
  const explicitOpenCampusUpdatesUrl = (
    process.env.OPEN_CAMPUS_UPDATES_URL || ''
  ).trim()
  if (
    openCampusClosed &&
    explicitOpenCampusUpdatesUrl &&
    !openCampusOtaCertExists
  ) {
    throw new Error(
      `OPEN_CAMPUS_UPDATES_URL is set (${explicitOpenCampusUpdatesUrl}), but code-signing certificate was not found at ${openCampusOtaCert}. Run scripts/ota/generate-keys.sh first.`,
    )
  }
  const openCampusUpdatesUrl = openCampusClosed
    ? explicitOpenCampusUpdatesUrl ||
      (openCampusUrl && openCampusOtaCertExists
        ? `${openCampusUrl.origin}/updates/manifest`
        : undefined)
    : undefined

  const UPDATES_ENABLED =
    (IS_TESTFLIGHT || IS_PRODUCTION) &&
    !process.env.DISABLE_UPDATES &&
    (!openCampusClosed ||
      (Boolean(openCampusUpdatesUrl) && openCampusOtaCertExists))

  const USE_SENTRY = Boolean(process.env.SENTRY_AUTH_TOKEN)

  /*
   * Local builds reuse an APK from `.expo/build-cache` when the native
   * fingerprint has not changed, so daily JS work does not pay Gradle's
   * configuration and packaging cost. CI and EAS builds keep the remote cache
   * (they set CI), and `OPEN_CAMPUS_REMOTE_BUILD_CACHE=1` opts a local build
   * back into the remote cache.
   */
  const IS_CI = process.env.CI === '1' || process.env.CI === 'true'
  const USE_LOCAL_BUILD_CACHE =
    !IS_CI && process.env.OPEN_CAMPUS_REMOTE_BUILD_CACHE !== '1'

  /*
   * Building React Native and Hermes from source dominates the native build.
   * `expo run:android` already narrows debug builds to the connected device's
   * ABI; this override covers release and E2E builds too. CI's E2E job runs on
   * the x86_64 emulator, so the nightly APK only needs that ABI. Set
   * `OPEN_CAMPUS_ANDROID_ARCHS=arm64-v8a` before `pnpm prebuild` to make a
   * device-only release build.
   */
  const ANDROID_BUILD_ARCHS_ENV = String(
    process.env.OPEN_CAMPUS_ANDROID_ARCHS ?? '',
  ).trim()
  const ANDROID_BUILD_ARCHS = ANDROID_BUILD_ARCHS_ENV
    ? ANDROID_BUILD_ARCHS_ENV.split(/[\s,]+/).filter(Boolean)
    : IS_E2E && IS_CI
      ? ['x86_64']
      : ['armeabi-v7a', 'arm64-v8a', 'x86', 'x86_64']

  /**
   * Apps the share sheet can detect, generated from the share platform
   * catalog. Changing these needs a native build.
   */
  const SHARE_PLATFORM_QUERIES = getNativeQueries()

  const IOS_ICON_FILE =
    PLATFORM === 'web' // web build doesn't like .icon files
      ? './assets/app-icons/ios_icon_default_next.png'
      : IS_TESTFLIGHT
        ? './assets/app-icons/ios_icon_testflight.icon'
        : './assets/app-icons/ios_icon_default.icon'

  return {
    expo: {
      version: VERSION,
      name: openCampusClosed
        ? process.env.OPEN_CAMPUS_APP_NAME || 'Open Campus'
        : 'Bluesky',
      slug: openCampusClosed
        ? process.env.OPEN_CAMPUS_APP_SLUG || 'open-campus'
        : 'bluesky',
      scheme: 'bluesky',
      owner: 'blueskysocial',
      runtimeVersion: openCampusClosed
        ? openCampusRuntimeVersion
        : {
            policy: 'appVersion',
          },
      icon: './assets/app-icons/ios_icon_default_next.png',
      userInterfaceStyle: 'automatic',
      primaryColor: '#006AFF',
      ios: {
        supportsTablet: true,
        bundleIdentifier: 'xyz.blueskyweb.app',
        appleTeamId: process.env.EXPO_APPLE_TEAM_ID,
        config: {
          usesNonExemptEncryption: false,
        },
        icon: IOS_ICON_FILE,
        infoPlist: {
          UISupportedInterfaceOrientations: ['UIInterfaceOrientationPortrait'],
          'UISupportedInterfaceOrientations~ipad': [
            'UIInterfaceOrientationPortrait',
            'UIInterfaceOrientationPortraitUpsideDown',
            'UIInterfaceOrientationLandscapeLeft',
            'UIInterfaceOrientationLandscapeRight',
          ],
          CADisableMinimumFrameDurationOnPhone: true,
          UIBackgroundModes: ['remote-notification'],
          NSUserActivityTypes: ['INSendMessageIntent'],
          LSApplicationQueriesSchemes: SHARE_PLATFORM_QUERIES.iosSchemes,
          NSCameraUsageDescription:
            'Used for profile pictures, posts, and other kinds of content.',
          NSPhotoLibraryAddUsageDescription:
            'Used to save images to your library.',
          NSPhotoLibraryUsageDescription:
            'Used for profile pictures, posts, and other kinds of content',
          CFBundleSpokenName: 'Blue Sky',
          CFBundleLocalizations: [
            'en',
            'an',
            'ast',
            'ca',
            'cs',
            'cy',
            'da',
            'de',
            'el',
            'eo',
            'es',
            'eu',
            'fi',
            'fr',
            'fy',
            'ga',
            'gd',
            'gl',
            'hi',
            'hu',
            'ia',
            'id',
            'it',
            'ja',
            'km',
            'ko',
            'ne',
            'nl',
            'pl',
            'pt-BR',
            'pt-PT',
            'ro',
            'ru',
            'sv',
            'th',
            'tr',
            'uk',
            'vi',
            'yue',
            'zh-Hans',
            'zh-Hant',
          ],
        },
        associatedDomains: ASSOCIATED_DOMAINS,
        entitlements: {
          'com.apple.developer.kernel.increased-memory-limit': true,
          'com.apple.developer.kernel.extended-virtual-addressing': true,
          'com.apple.security.application-groups': ['group.app.bsky'],
          'com.apple.developer.usernotifications.communication': true,
          // 'com.apple.developer.device-information.user-assigned-device-name': true,
          'com.apple.developer.declared-age-range': true,
        },
        privacyManifests: {
          NSPrivacyCollectedDataTypes: [
            {
              NSPrivacyCollectedDataType: 'NSPrivacyCollectedDataTypeCrashData',
              NSPrivacyCollectedDataTypeLinked: false,
              NSPrivacyCollectedDataTypeTracking: false,
              NSPrivacyCollectedDataTypePurposes: [
                'NSPrivacyCollectedDataTypePurposeAppFunctionality',
              ],
            },
            {
              NSPrivacyCollectedDataType:
                'NSPrivacyCollectedDataTypePerformanceData',
              NSPrivacyCollectedDataTypeLinked: false,
              NSPrivacyCollectedDataTypeTracking: false,
              NSPrivacyCollectedDataTypePurposes: [
                'NSPrivacyCollectedDataTypePurposeAppFunctionality',
              ],
            },
            {
              NSPrivacyCollectedDataType:
                'NSPrivacyCollectedDataTypeOtherDiagnosticData',
              NSPrivacyCollectedDataTypeLinked: false,
              NSPrivacyCollectedDataTypeTracking: false,
              NSPrivacyCollectedDataTypePurposes: [
                'NSPrivacyCollectedDataTypePurposeAppFunctionality',
              ],
            },
          ],
          NSPrivacyAccessedAPITypes: [
            {
              NSPrivacyAccessedAPIType:
                'NSPrivacyAccessedAPICategoryFileTimestamp',
              NSPrivacyAccessedAPITypeReasons: ['C617.1', '3B52.1', '0A2A.1'],
            },
            {
              NSPrivacyAccessedAPIType: 'NSPrivacyAccessedAPICategoryDiskSpace',
              NSPrivacyAccessedAPITypeReasons: ['E174.1', '85F4.1'],
            },
            {
              NSPrivacyAccessedAPIType:
                'NSPrivacyAccessedAPICategorySystemBootTime',
              NSPrivacyAccessedAPITypeReasons: ['35F9.1'],
            },
            {
              NSPrivacyAccessedAPIType:
                'NSPrivacyAccessedAPICategoryUserDefaults',
              NSPrivacyAccessedAPITypeReasons: ['CA92.1', '1C8F.1'],
            },
          ],
        },
      },
      android: {
        icon: './assets/app-icons/android_icon_default_next.png',
        adaptiveIcon: {
          foregroundImage: './assets/icon-android-foreground.png',
          monochromeImage: './assets/icon-android-monochrome.png',
          backgroundColor: '#006AFF',
        },
        googleServicesFile: openCampusClosed
          ? process.env.OPEN_CAMPUS_GOOGLE_SERVICES_FILE
          : './google-services.json',
        package: 'xyz.blueskyweb.app',
        blockedPermissions: ['android.permission.ACCESS_FINE_LOCATION'],
        intentFilters: [
          // Closed production builds only claim the campus host. Dev builds
          // still need the Metro loopback entry for testing.
          ...(openCampusClosed && !IS_DEV
            ? []
            : [
                {
                  action: 'VIEW',
                  autoVerify: true,
                  data: [
                    ...(openCampusClosed
                      ? []
                      : [
                          {
                            scheme: 'https',
                            host: 'bsky.app',
                          },
                        ]),
                    ...(IS_DEV
                      ? [
                          {
                            scheme: 'http',
                            host: 'localhost:19006',
                          },
                        ]
                      : []),
                  ],
                  category: ['BROWSABLE', 'DEFAULT'],
                },
              ]),
          ...(campusLinkHost
            ? [
                {
                  action: 'VIEW',
                  autoVerify: true,
                  data: [{scheme: 'https', host: campusLinkHost}],
                  category: ['BROWSABLE', 'DEFAULT'],
                },
              ]
            : []),
        ],
      },
      web: {
        bundler: 'metro',
        favicon: './assets/favicon.png',
      },
      updates: {
        ...(openCampusClosed
          ? openCampusUpdatesUrl
            ? {
                url: openCampusUpdatesUrl,
                requestHeaders: {
                  'expo-channel-name': openCampusOtaChannel,
                },
              }
            : {}
          : {url: 'https://updates.bsky.app/manifest'}),
        enabled: UPDATES_ENABLED,
        fallbackToCacheTimeout: 30000,
        codeSigningCertificate: UPDATES_ENABLED
          ? openCampusClosed
            ? openCampusOtaCert
            : './code-signing/certificate.pem'
          : undefined,
        codeSigningMetadata: UPDATES_ENABLED
          ? {
              keyid: 'main',
              alg: 'rsa-v1_5-sha256',
            }
          : undefined,
        checkAutomatically: 'NEVER',
      },
      plugins: [
        [
          'expo-dev-client',
          {
            toolsButton: false,
            ...(IS_E2E
              ? {
                  launchMode: 'most-recent',
                  skipOnboarding: true,
                  showMenuAtLaunch: false,
                  ios: {
                    defaultLaunchURL: 'http://localhost:8081',
                  },
                  android: {
                    defaultLaunchURL: 'http://10.0.2.2:8081',
                  },
                }
              : {}),
          },
        ],
        'expo-asset',
        'expo-sharing',
        'expo-video',
        [
          'expo-camera',
          {
            microphonePermission: false,
            recordAudioAndroid: false,
          },
        ],
        [
          'expo-image-picker',
          {
            microphonePermission: false,
          },
        ],
        [
          'expo-media-library',
          {
            preventAutomaticLimitedAccessAlert: true,
          },
        ],
        [
          'expo-localization',
          {
            /*
             * React Native 0.88 fixed Android RTL detection, which until then
             * always reported LTR. Opt out so Android keeps rendering LTR like
             * iOS, until RTL layouts get a proper QA pass.
             */
            supportsRTL: false,
          },
        ],
        'expo-web-browser',
        'expo-background-task',
        // edits expo-widgets' output, and mods run in reverse order
        './plugins/withTrendingWidget.js',
        [
          'expo-widgets',
          {
            bundleIdentifier: 'xyz.blueskyweb.app.BlueskyWidgets',
            groupIdentifier: 'group.app.bsky',
            enableAndroid: true,
            widgets: [
              {
                name: 'TrendingTopicsWidget',
                displayName: 'Trending Topics',
                description: openCampusClosed
                  ? 'See what people are talking about on Open Campus.'
                  : 'See what people are talking about on Bluesky.',
                ios: {
                  contentMarginsDisabled: true,
                  supportedFamilies: [
                    'systemSmall',
                    'systemMedium',
                    'systemLarge',
                  ],
                  // lets the widget render before the app is first opened
                  initialLayout:
                    'src/features/trendingWidget/TrendingTopicsWidget.ios.tsx',
                },
                android: {
                  // 4x3 cells, or 250x180dp on Android 11 and lower
                  minWidth: 250,
                  minHeight: 180,
                  targetCellWidth: 4,
                  targetCellHeight: 3,
                  // lets the widget render before the app is first opened
                  initialLayout:
                    'src/features/trendingWidget/TrendingTopicsWidget.android.tsx',
                },
              },
            ],
          },
        ],
        [
          'react-native-nano-icons',
          {
            /*
             * One font per codegen directory under `assets/icons/`, see
             * `scripts/icons/README.md`.
             */
            iconSets: ['ui', 'brands', 'community'].map(lane => ({
              inputDir: `./assets/icons/${lane}`,
              outputDir: './assets/nano-icons/nanoicons',
              fontFamily: `icons-${lane}`,
            })),
          },
        ],
        /*
         * Mods run in reverse registration order. Register the system bars
         * plugin before expo-navigation-bar, which removes
         * `android:windowLightNavigationBar` when no `style` is set.
         */
        './plugins/withAndroidStylesSystemBarsPlugin.js',
        ['expo-navigation-bar', {enforceContrast: false}],
        /*
         * Expo runs Gradle mods in reverse registration order. Keep Bitdrift
         * before Sentry so its plugins block is prepended after Sentry's apply
         * statement and remains at the top, as required by Gradle.
         */
        [
          '@bitdrift/react-native',
          {
            networkInstrumentation: true,
          },
        ],
        ...(USE_SENTRY
          ? [
              /** @type {[string, any]} */ ([
                '@sentry/react-native/expo',
                {
                  organization: 'blueskyweb',
                  project: 'app',
                  url: 'https://sentry.io',
                  experimental_android: {
                    enableAndroidGradlePlugin: true,
                  },
                },
              ]),
            ]
          : []),
        [
          'expo-build-properties',
          {
            ios: {
              deploymentTarget: '16.4',
              buildReactNativeFromSource: true,
              ccacheEnabled: IS_DEV,
              cxxLanguageStandard: 'c++23',
              extraPods: [
                {
                  name: 'MCEmojiPicker',
                  git: 'https://github.com/bluesky-social/MCEmojiPicker.git',
                  branch: 'main',
                },
              ],
            },
            android: {
              compileSdkVersion: 37,
              targetSdkVersion: 36,
              buildToolsVersion: '37.0.0',
              buildReactNativeFromSource: true,
              enableMinifyInReleaseBuilds: true,
              buildArchs: ANDROID_BUILD_ARCHS,
              usePrecompiledHeaders: true,
            },
          },
        ],
        [
          'expo-notifications',
          {
            icon: './assets/icon-android-notification.png',
            color: '#1185fe',
            sounds: PLATFORM === 'ios' ? ['assets/dm.aiff'] : ['assets/dm.mp3'],
          },
        ],
        './plugins/starterPackAppClipExtension/withStarterPackAppClip.js',
        './plugins/withGradleJVMHeapSizeIncrease.js',
        './plugins/withAndroidManifestLargeHeapPlugin.js',
        './plugins/withAndroidManifestFCMIconPlugin.js',
        './plugins/withAndroidManifestIntentQueriesPlugin.js',
        [
          './plugins/withAndroidManifestSharePlatformQueriesPlugin.js',
          {
            packages: SHARE_PLATFORM_QUERIES.androidPackages,
            schemes: SHARE_PLATFORM_QUERIES.androidSchemes,
          },
        ],
        './plugins/withAndroidManifestOptionalCameraPlugin.js',
        './plugins/withAndroidStylesAccentColorPlugin.js',
        './plugins/withAndroidNoJitpackPlugin.js',
        './plugins/withAndroidPreparedTextLayoutPlugin.js',
        './plugins/withAndroidComposeVersion.js',
        './plugins/withIOSWindowingControlStyle.js',
        './plugins/shareExtension/withShareExtensions.js',
        './plugins/notificationsExtension/withNotificationsExtension.js',
        [
          'expo-font',
          {
            ios: {
              /*
               * Uncompressed TTF rather than WOFF2: iOS decompresses WOFF2
               * fonts on every launch, which took ~200 ms of the startup
               * critical path. These are the same Inter 4.001 fonts as the
               * WOFF2 files used on web.
               */
              fonts: [
                './assets/fonts/inter/InterVariable.ttf',
                './assets/fonts/inter/InterVariable-Italic.ttf',
              ],
            },
            android: {
              fonts: [
                './assets/fonts/inter/InterVariable.woff2',
                './assets/fonts/inter/InterVariable-Italic.woff2',
                './assets/fonts/inter/Inter-Regular.otf',
                './assets/fonts/inter/Inter-Italic.otf',
                './assets/fonts/inter/Inter-Medium.otf',
                './assets/fonts/inter/Inter-MediumItalic.otf',
                './assets/fonts/inter/Inter-SemiBold.otf',
                './assets/fonts/inter/Inter-SemiBoldItalic.otf',
                './assets/fonts/inter/Inter-Bold.otf',
                './assets/fonts/inter/Inter-BoldItalic.otf',
              ],
            },
          },
        ],
        [
          'expo-splash-screen',
          {
            ios: {
              enableFullScreenImage_legacy: true, // iOS only
              backgroundColor: '#FFFFFF',
              image: './assets/splash/splash-neutral.png',
              resizeMode: 'cover',
              dark: {
                enableFullScreenImage_legacy: true, // iOS only
                backgroundColor: '#151D28',
                image: './assets/splash/splash-neutral-dark.png',
                resizeMode: 'cover',
              },
            },
            android: {
              backgroundColor: '#FFFFFF',
              image: './assets/splash/android-splash-logo-dark.png',
              imageWidth: 102, // even division of 306px
              dark: {
                backgroundColor: '#151D28',
                image: './assets/splash/android-splash-logo-white.png',
                imageWidth: 102,
              },
            },
          },
        ],
        [
          '@bsky.app/expo-dynamic-app-icon',
          {
            /**
             * Default set
             */
            default_light: {
              ios: './assets/app-icons/ios_icon_legacy_light.png',
              android: './assets/app-icons/android_icon_legacy_light.png',
              prerendered: true,
            },
            default_dark: {
              ios: './assets/app-icons/ios_icon_legacy_dark.png',
              android: './assets/app-icons/android_icon_legacy_dark.png',
              prerendered: true,
            },

            /**
             * Bluesky+ core set
             */
            core_aurora: {
              ios: './assets/app-icons/ios_icon_core_aurora.png',
              android: './assets/app-icons/android_icon_core_aurora.png',
              prerendered: true,
            },
            core_bonfire: {
              ios: './assets/app-icons/ios_icon_core_bonfire.png',
              android: './assets/app-icons/android_icon_core_bonfire.png',
              prerendered: true,
            },
            core_sunrise: {
              ios: './assets/app-icons/ios_icon_core_sunrise.png',
              android: './assets/app-icons/android_icon_core_sunrise.png',
              prerendered: true,
            },
            core_sunset: {
              ios: './assets/app-icons/ios_icon_core_sunset.png',
              android: './assets/app-icons/android_icon_core_sunset.png',
              prerendered: true,
            },
            core_midnight: {
              ios: './assets/app-icons/ios_icon_core_midnight.png',
              android: './assets/app-icons/android_icon_core_midnight.png',
              prerendered: true,
            },
            core_flat_blue: {
              ios: './assets/app-icons/ios_icon_core_flat_blue.png',
              android: './assets/app-icons/android_icon_core_flat_blue.png',
              prerendered: true,
            },
            core_flat_white: {
              ios: './assets/app-icons/ios_icon_core_flat_white.png',
              android: './assets/app-icons/android_icon_core_flat_white.png',
              prerendered: true,
            },
            core_flat_black: {
              ios: './assets/app-icons/ios_icon_core_flat_black.png',
              android: './assets/app-icons/android_icon_core_flat_black.png',
              prerendered: true,
            },
            core_classic: {
              ios: './assets/app-icons/ios_icon_core_classic.png',
              android: './assets/app-icons/android_icon_core_classic.png',
              prerendered: true,
            },
          },
        ],
        ['expo-screen-orientation'],
        [
          'expo-location',
          {
            locationWhenInUsePermission: openCampusClosed
              ? 'Open Campus uses your approximate location via GPS to determine the content and features available in your region.'
              : 'Bluesky uses your approximate location via GPS to determine the content and features available in your region.',
            locationAlwaysAndWhenInUsePermission: false,
            locationAlwaysPermission: false,
            motionUsagePermission: false,
            locationFullAccuracyPermission: false,
            isIosReducedAccuracyByDefault: true,
          },
        ],
        [
          'expo-contacts',
          {
            contactsPermission: openCampusClosed
              ? 'I agree to allow Open Campus to use my contacts for friend discovery until I opt out.'
              : 'I agree to allow Bluesky to use my contacts for friend discovery until I opt out.',
          },
        ],
      ],
      extra: {
        eas: {
          build: {
            experimental: {
              ios: {
                appExtensions: [
                  {
                    targetName: 'Share-with-Bluesky',
                    bundleIdentifier: 'xyz.blueskyweb.app.Share-with-Bluesky',
                    entitlements: {
                      'com.apple.security.application-groups': [
                        'group.app.bsky',
                      ],
                    },
                  },
                  {
                    targetName: 'BlueskyNSE',
                    bundleIdentifier: 'xyz.blueskyweb.app.BlueskyNSE',
                    entitlements: {
                      'com.apple.security.application-groups': [
                        'group.app.bsky',
                      ],
                    },
                  },
                  {
                    targetName: 'BlueskyClip',
                    bundleIdentifier: 'xyz.blueskyweb.app.AppClip',
                    parentBundleIdentifier: 'xyz.blueskyweb.app',
                    entitlements: {
                      'com.apple.security.application-groups': [
                        'group.app.bsky',
                      ],
                      'com.apple.developer.parent-application-identifiers': [
                        '$(AppIdentifierPrefix)xyz.blueskyweb.app',
                      ],
                      'com.apple.developer.associated-domains':
                        ASSOCIATED_DOMAINS,
                    },
                  },
                ],
              },
            },
          },
          projectId: '55bd077a-d905-4184-9c7f-94789ba0f302',
        },
      },
      experiments: {
        baseUrl: '/static',
        buildCacheProvider: USE_LOCAL_BUILD_CACHE
          ? {
              /*
               * The stock local provider keys only on fingerprint + variant,
               * but `expo run:android` builds an APK for the connected
               * device's ABI. Wrap it so an x86_64 emulator build is never
               * installed on an arm64 phone (and vice versa).
               */
              plugin: './scripts/localAndroidBuildCache.cjs',
              options: {},
            }
          : 'eas',
      },
    },
  }
}
