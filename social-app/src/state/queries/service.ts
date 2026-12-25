import {useQuery} from '@tanstack/react-query'

import {DEFAULT_SERVICE} from '#/lib/constants'
import {createServiceClient} from '#/lib/lexClient'
import {
  main as comAtprotoServerDescribeServer,
} from '#/lexicons/com/atproto/server/describeServer'

const RQKEY_ROOT = 'service'
export const RQKEY = (serviceUrl: string) => [RQKEY_ROOT, serviceUrl]

export function useServiceQuery(serviceUrl: string) {
  return useQuery({
    queryKey: RQKEY(serviceUrl),
    queryFn: async () => {
      /*
       * The host is whatever the user typed or picked, so this describes it
       * through a one-off service client rather than a session-scoped one.
       */
      const client = createServiceClient(serviceUrl)
      return await client.call(comAtprotoServerDescribeServer)
    },
    enabled: isValidUrl(serviceUrl),
  })
}

export function useInviteCodeRequired(enabled = true) {
  const {data} = useServiceQuery(enabled ? DEFAULT_SERVICE : '')
  return Boolean(data?.inviteCodeRequired)
}

function isValidUrl(url: string) {
  try {
    // eslint-disable-next-line @typescript-eslint/no-unused-vars
    const urlp = new URL(url)
    return true
  } catch {
    return false
  }
}
