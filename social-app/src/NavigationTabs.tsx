import {
  type ComponentProps,
  type JSX,
  lazy,
  Suspense,
  useCallback,
  useEffect,
} from 'react'
import {
  type BottomTabBarProps,
  createBottomTabNavigator,
} from '@react-navigation/bottom-tabs'
import {StackActions} from '@react-navigation/native'

import {getCurrentRoute, getTabState, TabState} from '#/lib/routes/helpers'
import {type SidebarTab} from '#/lib/routes/tab-to-nav-item'
import {
  type BottomTabNavigatorParams,
  type CommonNavigatorParams,
  type HomeTabNavigatorParams,
  type MessagesTabNavigatorParams,
  type MyProfileTabNavigatorParams,
  type NotificationsTabNavigatorParams,
  type SearchTabNavigatorParams,
} from '#/lib/routes/types'
import {emitSoftReset} from '#/state/events'
import {useSession} from '#/state/session'
import {useOnboardingState} from '#/state/shell'
import {useLoggedOutView} from '#/state/shell/logged-out'
import {useShellLayout} from '#/state/shell/shell-layout'
import {createNativeStackNavigatorWithAuth} from '#/view/shell/createNativeStackNavigatorWithAuth'
import {getNativeTabBarVisibility} from '#/view/shell/nativeTabBarVisibility'
import {useBreakpoints, useTheme} from '#/alf'
import {IS_LIQUID_GLASS} from '#/env'
import {
  HomeScreen,
  MessagesScreen,
  NotificationsScreen,
  ProfileScreen,
  SearchScreen,
} from '#/navigationScreens'
import {commonScreens, type Flat, screenOptions} from './Navigation'

const HomeTab = createNativeStackNavigatorWithAuth<HomeTabNavigatorParams>()
const SearchTab = createNativeStackNavigatorWithAuth<SearchTabNavigatorParams>()
const NotificationsTab =
  createNativeStackNavigatorWithAuth<NotificationsTabNavigatorParams>()
const MyProfileTab =
  createNativeStackNavigatorWithAuth<MyProfileTabNavigatorParams>()
const MessagesTab =
  createNativeStackNavigatorWithAuth<MessagesTabNavigatorParams>()
const SecondaryTab = createNativeStackNavigatorWithAuth<CommonNavigatorParams>()
const Tab = createBottomTabNavigator<BottomTabNavigatorParams>()

const LazyDesktopLeftNav = lazy(() =>
  import('#/view/shell/desktop/LeftNav').then(m => ({
    default: m.DesktopLeftNav,
  })),
)
const LazyBottomBar = lazy(() =>
  import('#/view/shell/bottom-bar/BottomBar').then(m => ({
    default: m.BottomBar,
  })),
)

/**
 * The TabsNavigator is used by native mobile to represent the routes
 * in 3 distinct tab-stacks with a different root screen on each.
 */
export function TabsNavigator({
  layout,
}: {
  layout: ComponentProps<typeof Tab.Navigator>['layout']
}) {
  const tabBar = useCallback(
    (props: JSX.IntrinsicAttributes & BottomTabBarProps) => (
      <NativeTabBar {...props} />
    ),
    [],
  )

  return (
    <Tab.Navigator
      initialRouteName="HomeTab"
      backBehavior="initialRoute"
      screenOptions={{headerShown: false, lazy: true}}
      tabBar={tabBar}
      layout={layout}>
      <Tab.Screen name="HomeTab" getComponent={() => HomeTabNavigator} />
      <Tab.Screen name="SearchTab" getComponent={() => SearchTabNavigator} />
      <Tab.Screen
        name="MessagesTab"
        getComponent={() => MessagesTabNavigator}
      />
      <Tab.Screen
        name="NotificationsTab"
        getComponent={() => NotificationsTabNavigator}
      />
      <Tab.Screen
        name="MyProfileTab"
        getComponent={() => MyProfileTabNavigator}
      />
      <Tab.Screen
        name="AtmosphereTab"
        getComponent={() => AtmosphereTabNavigator}
      />
      <Tab.Screen name="FeedsTab" getComponent={() => FeedsTabNavigator} />
      <Tab.Screen name="ListsTab" getComponent={() => ListsTabNavigator} />
      <Tab.Screen
        name="BookmarksTab"
        getComponent={() => BookmarksTabNavigator}
      />
      <Tab.Screen
        name="SettingsTab"
        getComponent={() => SettingsTabNavigator}
      />
    </Tab.Navigator>
  )
}

function SecondaryTabNavigator({
  initialRouteName,
}: {
  initialRouteName: keyof CommonNavigatorParams
}) {
  const t = useTheme()
  return (
    <SecondaryTab.Navigator
      screenOptions={screenOptions(t)}
      initialRouteName={initialRouteName}>
      {commonScreens(SecondaryTab as typeof Flat)}
    </SecondaryTab.Navigator>
  )
}

function AtmosphereTabNavigator() {
  return <SecondaryTabNavigator initialRouteName="Atmosphere" />
}

function FeedsTabNavigator() {
  return <SecondaryTabNavigator initialRouteName="Feeds" />
}

function ListsTabNavigator() {
  return <SecondaryTabNavigator initialRouteName="Lists" />
}

function BookmarksTabNavigator() {
  return <SecondaryTabNavigator initialRouteName="Bookmarks" />
}

function SettingsTabNavigator() {
  return <SecondaryTabNavigator initialRouteName="Settings" />
}

function NativeTabBar(props: BottomTabBarProps) {
  const {gtMobile} = useBreakpoints()
  const {hasSession, currentAccount} = useSession()
  const onboardingState = useOnboardingState()
  const {showLoggedOut} = useLoggedOutView()
  const {footerHeight} = useShellLayout()
  const currentRouteName = getCurrentRoute(props.state).name
  const {showTabletSidebar, hideTabBar} = getNativeTabBarVisibility({
    gtMobile,
    hasSession,
    signupQueued: !!currentAccount?.signupQueued,
    showLoggedOut,
    onboardingActive: onboardingState.isActive,
    isVideoFeed: currentRouteName === 'VideoFeed',
  })

  useEffect(() => {
    if (showTabletSidebar || hideTabBar) {
      footerHeight.set(0)
    }
  }, [showTabletSidebar, hideTabBar, footerHeight])

  const onNavigateTab = (tab: SidebarTab) => {
    const state = props.navigation.getState()
    const tabState = getTabState(state, tab)
    if (tabState === TabState.InsideAtRoot) {
      emitSoftReset()
    } else if (tabState === TabState.Inside) {
      const target = state.routes.find(route => route.name === `${tab}Tab`)
        ?.state?.key
      if (target) {
        props.navigation.dispatch({
          ...StackActions.popToTop(),
          target,
        })
      } else {
        props.navigation.reset({
          index: 0,
          routes: [{name: `${tab}Tab`}],
        })
      }
    } else {
      // The tab navigator route names mirror the shared navigation tab names.
      props.navigation.navigate(`${tab}Tab`)
    }
  }

  if (hideTabBar) {
    return null
  }

  if (showTabletSidebar) {
    return (
      <Suspense fallback={null}>
        <LazyDesktopLeftNav
          routeName={currentRouteName}
          onNavigateTab={onNavigateTab}
        />
      </Suspense>
    )
  }

  return (
    <Suspense fallback={null}>
      <LazyBottomBar {...props} />
    </Suspense>
  )
}

export function HomeTabNavigator() {
  const t = useTheme()
  const {gtMobile} = useBreakpoints()

  const BLURRED_SCROLL_EDGE_EFFECT =
    IS_LIQUID_GLASS && !gtMobile
      ? ({
          headerShown: true,
          headerTransparent: true,
          headerTitle: '',
          headerBackVisible: false,
          scrollEdgeEffects: {
            top: 'soft',
          },
        } as const)
      : {}

  return (
    <HomeTab.Navigator screenOptions={screenOptions(t)} initialRouteName="Home">
      <HomeTab.Screen
        name="Home"
        getComponent={() => HomeScreen}
        options={BLURRED_SCROLL_EDGE_EFFECT}
      />
      <HomeTab.Screen
        name="Start"
        getComponent={() => HomeScreen}
        options={BLURRED_SCROLL_EDGE_EFFECT}
      />
      {commonScreens(HomeTab as typeof Flat)}
    </HomeTab.Navigator>
  )
}

function SearchTabNavigator() {
  const t = useTheme()
  return (
    <SearchTab.Navigator
      screenOptions={screenOptions(t)}
      initialRouteName="Search">
      <SearchTab.Screen name="Search" getComponent={() => SearchScreen} />
      {commonScreens(SearchTab as typeof Flat)}
    </SearchTab.Navigator>
  )
}

function NotificationsTabNavigator() {
  const t = useTheme()
  return (
    <NotificationsTab.Navigator
      screenOptions={screenOptions(t)}
      initialRouteName="Notifications">
      <NotificationsTab.Screen
        name="Notifications"
        getComponent={() => NotificationsScreen}
        options={{requireAuth: true}}
      />
      {commonScreens(NotificationsTab as typeof Flat)}
    </NotificationsTab.Navigator>
  )
}

function MyProfileTabNavigator() {
  const t = useTheme()
  return (
    <MyProfileTab.Navigator
      screenOptions={screenOptions(t)}
      initialRouteName="MyProfile">
      <MyProfileTab.Screen
        // MyProfile is not in AllNavigationParams - asserting as Profile at least
        // gives us typechecking for initialParams -sfn
        name={'MyProfile' as 'Profile'}
        getComponent={() => ProfileScreen}
        initialParams={{name: 'me', hideBackButton: true}}
      />
      {commonScreens(MyProfileTab as unknown as typeof Flat)}
    </MyProfileTab.Navigator>
  )
}

function MessagesTabNavigator() {
  const t = useTheme()
  return (
    <MessagesTab.Navigator
      screenOptions={screenOptions(t)}
      initialRouteName="Messages">
      <MessagesTab.Screen
        name="Messages"
        getComponent={() => MessagesScreen}
        options={({route}) => ({
          requireAuth: true,
          animationTypeForReplace: route.params?.animation ?? 'push',
        })}
      />
      {commonScreens(MessagesTab as typeof Flat)}
    </MessagesTab.Navigator>
  )
}

