import type React from 'react'

type ScopeLike = {
  addAttachment: (attachment: Record<string, unknown>) => void
  captureMessage: (message: string, level?: string) => string
  setTag: (key: string, value: unknown) => void
  setTags: (tags: Record<string, unknown>) => void
  setExtra: (key: string, value: unknown) => void
  setExtras: (extras: Record<string, unknown>) => void
  setContext: (name: string, context: Record<string, unknown> | null) => void
  setLevel: (level: string) => void
  setFingerprint: (fingerprint: string[]) => void
  setUser: (user: Record<string, unknown> | null) => void
}

const noopScope: ScopeLike = {
  addAttachment() {},
  captureMessage() {
    return ''
  },
  setTag() {},
  setTags() {},
  setExtra() {},
  setExtras() {},
  setContext() {},
  setLevel() {},
  setFingerprint() {},
  setUser() {},
}

const noopSpan = {
  end() {},
  setAttribute(_key: string, _value: unknown) {},
  setAttributes(_attrs: Record<string, unknown>) {},
  setStatus(_status: unknown) {},
  updateName(_name: string) {},
}

/**
 * Open Campus runs in closed mode with Sentry disabled (`SENTRY_DSN` unset).
 * Keep the curated `Sentry` surface as a zero-dependency no-op shim so callers
 * and tests stay intact without bundling `@sentry/browser` or
 * `@sentry/react-native`.
 */
export const Sentry = {
  addBreadcrumb(_breadcrumb: unknown, _hint?: unknown) {},
  captureException(_exception: unknown, _hint?: unknown) {
    return ''
  },
  captureFeedback(_feedback: unknown, _hint?: unknown) {
    return ''
  },
  captureMessage(_message: string, _captureContext?: unknown) {
    return ''
  },
  featureFlagsIntegration() {
    return {
      name: 'FeatureFlags',
      addFeatureFlag(_name: string, _value: unknown) {},
    }
  },
  getClient() {
    return undefined as
      | {
          getIntegrationByName?: (name: string) =>
            | {
                addFeatureFlag?: (name: string, value: unknown) => void
              }
            | undefined
        }
      | undefined
  },
  setUser(_user: Record<string, unknown> | null) {},
  startInactiveSpan(_options: unknown) {
    return noopSpan
  },
  withActiveSpan<T>(_span: unknown, callback: () => T): T {
    return callback()
  },
  withScope<T>(callback: (scope: ScopeLike) => T): T {
    return callback(noopScope)
  },
  wrap<P extends Record<string, unknown>>(
    component: React.ComponentType<P>,
  ): React.ComponentType<P> {
    return component
  },
}
