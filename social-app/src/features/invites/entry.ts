import {useNavigation} from '@react-navigation/native'

import {getCommonNavigationAction} from '#/lib/routes/navigation'
import {type NavigationProp} from '#/lib/routes/types'
import {useDialogControl} from '#/components/Dialog'
import {useAnalytics} from '#/analytics'
import {IS_NATIVE, OPEN_CAMPUS_CLOSED} from '#/env'

export function useInviteEntry(logContext: 'Drawer' | 'ProfileHeader') {
  const navigation = useNavigation<NavigationProp>()
  const ax = useAnalytics()
  const inviteFriendsControl = useDialogControl()

  const canOpen = OPEN_CAMPUS_CLOSED || IS_NATIVE

  const openInviteEntry = () => {
    if (OPEN_CAMPUS_CLOSED) {
      navigation.dispatch(
        getCommonNavigationAction(
          {name: 'InviteCodes', params: undefined},
          navigation.getState(),
        ),
      )
      return
    }
    ax.metric('invite:dialog:open', {logContext})
    inviteFriendsControl.open()
  }

  return {
    canOpen,
    openInviteEntry,
    inviteFriendsControl,
  }
}
