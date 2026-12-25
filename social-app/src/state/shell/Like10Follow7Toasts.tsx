import {type RefObject} from 'react'
import {msg} from '@lingui/core/macro'
import {useLingui} from '@lingui/react'

import {
  ProgressGuideToast,
  type ProgressGuideToastRef,
} from '#/components/ProgressGuide/Toast'

export default function Like10Follow7Toasts({
  firstLikeToastRef,
  fifthLikeToastRef,
  tenthLikeToastRef,
  fifthFollowToastRef,
  tenthFollowToastRef,
}: {
  firstLikeToastRef: RefObject<ProgressGuideToastRef | null>
  fifthLikeToastRef: RefObject<ProgressGuideToastRef | null>
  tenthLikeToastRef: RefObject<ProgressGuideToastRef | null>
  fifthFollowToastRef: RefObject<ProgressGuideToastRef | null>
  tenthFollowToastRef: RefObject<ProgressGuideToastRef | null>
}) {
  const {_} = useLingui()

  return (
    <>
      <ProgressGuideToast
        ref={firstLikeToastRef}
        title={_(msg`Your first like!`)}
        subtitle={_(msg`Like 10 posts to train the Discover feed`)}
      />
      <ProgressGuideToast
        ref={fifthLikeToastRef}
        title={_(msg`Half way there!`)}
        subtitle={_(msg`Like 10 posts to train the Discover feed`)}
      />
      <ProgressGuideToast
        ref={tenthLikeToastRef}
        title={_(msg`Task complete - 10 likes!`)}
        subtitle={_(msg`The Discover feed now knows what you like`)}
      />
      <ProgressGuideToast
        ref={fifthFollowToastRef}
        title={_(msg`Half way there!`)}
        subtitle={_(msg`Follow 10 accounts`)}
      />
      <ProgressGuideToast
        ref={tenthFollowToastRef}
        title={_(msg`Task complete - 10 follows!`)}
        subtitle={_(msg`You've found some people to follow`)}
      />
    </>
  )
}
