import {useMutation} from '@tanstack/react-query'

import {checkAndFormatResetCode} from '#/lib/strings/password'
import {usePdsClient, useSession, useSessionApi} from '#/state/session'
import {
  main as comAtprotoServerUpdateEmail,
} from '#/lexicons/com/atproto/server/updateEmail'

export function useManageEmail2FA() {
  const pdsClient = usePdsClient()
  const {currentAccount} = useSession()
  const {refreshSession} = useSessionApi()

  return useMutation({
    mutationFn: async ({
      enabled,
      token,
    }:
      {enabled: true; token?: undefined} | {enabled: false; token: string}) => {
      if (!currentAccount?.email) {
        throw new Error('No email found for the current account')
      }

      await pdsClient.call(comAtprotoServerUpdateEmail, {
        email: currentAccount.email,
        emailAuthFactor: enabled,
        token: token ? checkAndFormatResetCode(token) || token : token,
      })
      // will update session state at root of app
      await refreshSession()
    },
  })
}
