import {
  lazy,
  Suspense,
  useCallback,
  useEffect,
  useLayoutEffect,
  useState,
} from 'react'
import {StyleSheet, TouchableWithoutFeedback, View} from 'react-native'
import {msg} from '@lingui/core/macro'
import {useLingui} from '@lingui/react'
import {useNavigation} from '@react-navigation/native'
import {RemoveScrollBar} from 'react-remove-scroll-bar'

import {useIntentHandler} from '#/lib/hooks/useIntentHandler'
import {type NavigationProp} from '#/lib/routes/types'
import {STALE} from '#/state/queries'
import {usePreferencesQuery} from '#/state/queries/preferences'
import {useProfileQuery} from '#/state/queries/profile-query'
import {useSession} from '#/state/session'
import {useIsDrawerOpen, useSetDrawerOpen} from '#/state/shell'
import {useComposerState} from '#/state/shell/composer'
import {useCloseAllActiveElements} from '#/state/util'
import {ErrorBoundary} from '#/view/com/util/ErrorBoundary'
import {atoms as a, select, useBreakpoints, useTheme, utils} from '#/alf'
import {AgeAssuranceRedirectDialog} from '#/components/ageAssurance/AgeAssuranceRedirectDialog'
import {createLazyDialog} from '#/components/Dialog/LazyDialog'
import {useGlobalDialogsControlContext} from '#/components/dialogs/Context'
import {isSnoozed} from '#/components/dialogs/nuxs/snoozing'
import {useWelcomeModal} from '#/components/hooks/useWelcomeModal'
import {useLightbox} from '#/components/Lightbox/state'
import {
  Outlet as PolicyUpdateOverlayPortalOutlet,
  usePolicyUpdateContext,
} from '#/components/PolicyUpdateOverlay'
import {Outlet as PortalOutlet} from '#/components/Portal'
import {useAgeAssurance} from '#/ageAssurance'
import {RedirectOverlay} from '#/ageAssurance/components/RedirectOverlay'
import {PassiveAnalytics} from '#/analytics/PassiveAnalytics'
import {FlatNavigator, RoutesContainer} from '#/Navigation'

const LazyComposer = lazy(() =>
  import('./Composer').then(m => ({default: m.Composer})),
)
const LazyDeactivated = lazy(() =>
  import('#/screens/Deactivated').then(m => ({default: m.Deactivated})),
)
const LazyTakendown = lazy(() =>
  import('#/screens/Takendown').then(m => ({default: m.Takendown})),
)
const LazyWelcomeModal = lazy(() =>
  import('#/components/WelcomeModal').then(m => ({default: m.WelcomeModal})),
)
const LazyDataUnavailableScreen = lazy(() =>
  import('#/ageAssurance/components/DataUnavailableScreen').then(m => ({
    default: m.DataUnavailableScreen,
  })),
)
const LazyNoAccessScreen = lazy(() =>
  import('#/ageAssurance/components/NoAccessScreen').then(m => ({
    default: m.NoAccessScreen,
  })),
)
const LazyDrawerContent = lazy(() =>
  import('./Drawer').then(m => ({default: m.DrawerContent})),
)
const LazyNuxDialogs = lazy(() =>
  import('#/components/dialogs/nuxs').then(m => ({default: m.NuxDialogs})),
)
const LazyLightbox = lazy(() =>
  import('#/components/Lightbox').then(m => ({default: m.Lightbox})),
)

function LazyComposerSlot() {
  const composerState = useComposerState()
  if (!composerState) {
    return null
  }
  return (
    <Suspense fallback={null}>
      <LazyComposer />
    </Suspense>
  )
}

function LazyLightboxSlot() {
  const {activeLightbox} = useLightbox()
  if (!activeLightbox) {
    return null
  }
  return (
    <Suspense fallback={null}>
      <LazyLightbox />
    </Suspense>
  )
}

const GROUP_CHATS_NUX_CUTOFF_MS = Date.parse('2026-06-11T00:00:00.000Z')

function LazyNuxDialogsSlot() {
  const {currentAccount} = useSession()
  const {data: preferences} = usePreferencesQuery()
  const {data: profile} = useProfileQuery({
    did: currentAccount?.did,
    staleTime: STALE.INFINITY,
  })
  if (
    !preferences ||
    !profile?.createdAt ||
    profile.createdAt === '0001-01-01T00:00:00.000Z'
  ) {
    return null
  }
  if (Date.parse(profile.createdAt) > GROUP_CHATS_NUX_CUTOFF_MS) {
    return null
  }
  const completed = preferences.bskyAppState?.nuxs?.some(
    n => n.id === 'GroupChatsAnnouncement' && n.completed,
  )
  if (completed || isSnoozed()) {
    return null
  }
  return (
    <Suspense fallback={null}>
      <LazyNuxDialogs />
    </Suspense>
  )
}

function useMutedWordsDialogControl() {
  return useGlobalDialogsControlContext().mutedWordsDialogControl
}
function useSigninDialogControl() {
  return useGlobalDialogsControlContext().signinDialogControl
}
function useEmailDialogControl() {
  return useGlobalDialogsControlContext().emailDialogControl.control
}
function useLinkWarningDialogControl() {
  return useGlobalDialogsControlContext().linkWarningDialogControl.control
}
function useReportDialogControl() {
  return useGlobalDialogsControlContext().reportDialogControl.control
}

const LazyMutedWordsDialog = createLazyDialog(
  () => import('#/components/dialogs/MutedWords').then(m => m.MutedWordsDialog),
  useMutedWordsDialogControl,
)
const LazySigninDialog = createLazyDialog(
  () => import('#/components/dialogs/Signin').then(m => m.SigninDialog),
  useSigninDialogControl,
)
const LazyEmailDialog = createLazyDialog(
  () => import('#/components/dialogs/EmailDialog').then(m => m.EmailDialog),
  useEmailDialogControl,
)
const LazyLinkWarningDialog = createLazyDialog(
  () =>
    import('#/components/dialogs/LinkWarning').then(m => m.LinkWarningDialog),
  useLinkWarningDialogControl,
)
const LazyGlobalReportDialog = createLazyDialog(
  () =>
    import('#/components/moderation/ReportDialog').then(
      m => m.GlobalReportDialog,
    ),
  useReportDialogControl,
)

function ShellInner() {
  const navigator = useNavigation<NavigationProp>()
  const {hasSession} = useSession()
  const closeAllActiveElements = useCloseAllActiveElements()
  const {state: policyUpdateState} = usePolicyUpdateContext()
  const welcomeModalControl = useWelcomeModal()

  useIntentHandler()

  useEffect(() => {
    const unsubscribe = navigator.addListener('state', () => {
      closeAllActiveElements()
    })
    return unsubscribe
  }, [navigator, closeAllActiveElements])

  const drawerLayout = useCallback(
    ({children}: {children: React.ReactNode}) => (
      <DrawerLayout>{children}</DrawerLayout>
    ),
    [],
  )
  return (
    <>
      <ErrorBoundary>
        <FlatNavigator layout={drawerLayout} />
      </ErrorBoundary>
      <LazyComposerSlot />
      <LazyMutedWordsDialog />
      <LazySigninDialog />
      <LazyEmailDialog />
      <AgeAssuranceRedirectDialog />
      <LazyLinkWarningDialog />
      <LazyLightboxSlot />
      {hasSession && <LazyNuxDialogsSlot />}
      <LazyGlobalReportDialog />

      {welcomeModalControl.isOpen && (
        <Suspense fallback={null}>
          <LazyWelcomeModal control={welcomeModalControl} />
        </Suspense>
      )}

      {/* Until policy update has been completed by the user, don't render anything that is portaled */}
      {policyUpdateState.completed && (
        <>
          <PortalOutlet />
        </>
      )}

      <PolicyUpdateOverlayPortalOutlet />
    </>
  )
}

function DrawerLayout({children}: {children: React.ReactNode}) {
  const t = useTheme()
  const isDrawerOpen = useIsDrawerOpen()
  const setDrawerOpen = useSetDrawerOpen()
  const {gtTablet} = useBreakpoints()
  const {_} = useLingui()
  const showDrawer = !gtTablet && isDrawerOpen
  const [showDrawerDelayedExit, setShowDrawerDelayedExit] = useState(showDrawer)

  useLayoutEffect(() => {
    if (showDrawer !== showDrawerDelayedExit) {
      if (showDrawer) {
        setShowDrawerDelayedExit(true)
      } else {
        const timeout = setTimeout(() => {
          setShowDrawerDelayedExit(false)
        }, 160)
        return () => clearTimeout(timeout)
      }
    }
  }, [showDrawer, showDrawerDelayedExit])

  return (
    <>
      {children}
      {showDrawerDelayedExit && (
        <>
          <RemoveScrollBar />
          <TouchableWithoutFeedback
            onPress={ev => {
              // Only close if press happens outside of the drawer
              if (ev.target === ev.currentTarget) {
                setDrawerOpen(false)
              }
            }}
            accessibilityLabel={_(msg`Close drawer menu`)}
            accessibilityHint="">
            <View
              style={[
                styles.drawerMask,
                {
                  backgroundColor: showDrawer
                    ? select(t.name, {
                        light: utils.alpha(t.palette.primary_800, 0.1),
                        dark: utils.alpha(t.palette.primary_300, 0.1),
                        dim: 'rgba(10, 13, 16, 0.8)',
                      })
                    : 'transparent',
                },
                a.transition_color,
              ]}>
              <View
                style={[
                  styles.drawerContainer,
                  showDrawer ? a.slide_in_left : a.slide_out_left,
                ]}>
                <Suspense fallback={null}>
                  <LazyDrawerContent />
                </Suspense>
              </View>
            </View>
          </TouchableWithoutFeedback>
        </>
      )}
    </>
  )
}

export function Shell() {
  const t = useTheme()
  const aa = useAgeAssurance()
  const {currentAccount} = useSession()
  return (
    <View style={[a.util_screen_outer, t.atoms.bg]}>
      {currentAccount?.status === 'takendown' ? (
        <Suspense fallback={null}>
          <LazyTakendown />
        </Suspense>
      ) : currentAccount?.status === 'deactivated' ? (
        <Suspense fallback={null}>
          <LazyDeactivated />
        </Suspense>
      ) : (
        <>
          {aa.state.error === 'account-data' ? (
            <Suspense fallback={null}>
              <LazyDataUnavailableScreen />
            </Suspense>
          ) : aa.state.access === aa.Access.None ? (
            <Suspense fallback={null}>
              <LazyNoAccessScreen />
            </Suspense>
          ) : (
            <RoutesContainer>
              <ShellInner />
            </RoutesContainer>
          )}

          <RedirectOverlay />
        </>
      )}

      <PassiveAnalytics />
    </View>
  )
}

const styles = StyleSheet.create({
  drawerMask: {
    ...a.fixed,
    width: '100%',
    height: '100%',
    top: 0,
    left: 0,
  },
  drawerContainer: {
    display: 'flex',
    ...a.fixed,
    top: 0,
    left: 0,
    height: '100%',
    width: 330,
    maxWidth: '80%',
  },
})
