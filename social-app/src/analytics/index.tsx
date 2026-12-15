import {createContext, useContext, useMemo} from 'react'

import {Logger} from '#/logger'
import {Features, features as feats, init, refresh} from '#/analytics/features'
import {
  getAndMigrateDeviceId,
  getDeviceId,
  getSessionId,
} from '#/analytics/identifiers'
import {type MergeableMetadata, type Metadata} from '#/analytics/metadata'
import {type Metrics} from '#/analytics/metrics'

export * as utils from '#/analytics/utils'
export const features = {init, refresh}
export {Features} from '#/analytics/features'
export {type Metrics} from '#/analytics/metrics'
export const setupDeviceId = getAndMigrateDeviceId()

type WidenPrimitives<T> = T extends string
  ? string
  : T extends number
    ? number
    : T extends boolean
      ? boolean
      : T

type LoggerType = {
  debug: Logger['debug']
  info: Logger['info']
  log: Logger['log']
  warn: Logger['warn']
  error: Logger['error']
  useChild: (context: Exclude<Logger['context'], undefined>) => LoggerType
  Context: typeof Logger.Context
}

export type AnalyticsContextType = {
  metadata: Metadata
  logger: LoggerType
  metric: <E extends keyof Metrics>(
    event: E,
    payload: Metrics[E],
    metadata?: MergeableMetadata,
  ) => void
  features: typeof Features & {
    enabled(feature: Features): boolean
    getValue<T>(feature: Features, defaultValue: T): WidenPrimitives<T>
  }
}

export type AnalyticsBaseContextType = Omit<AnalyticsContextType, 'features'>

function createLogger(
  context: Logger['context'],
  metadata: Record<string, unknown>,
): LoggerType {
  const logger = Logger.create(context, metadata)
  const currentLogger = () => {
    logger.ambientMetadata = {
      ...metadata,
      deviceId: metadata.deviceId ?? getDeviceId() ?? 'unknown',
      sessionId: getSessionId(),
    }
    return logger
  }
  return {
    debug: (...args) => currentLogger().debug(...args),
    info: (...args) => currentLogger().info(...args),
    log: (...args) => currentLogger().log(...args),
    warn: (...args) => currentLogger().warn(...args),
    error: (...args) => currentLogger().error(...args),
    useChild: (childContext: Exclude<Logger['context'], undefined>) => {
      // oxlint-disable-next-line react-hooks/exhaustive-deps
      return useMemo(() => createLogger(childContext, metadata), [childContext])
    },
    Context: Logger.Context,
  }
}

const noopMetric: AnalyticsBaseContextType['metric'] = () => {}

const STATIC_FEATURES: AnalyticsContextType['features'] = {
  ...Features,
  enabled: (feature: Features) => feats.isOn(feature),
  getValue: <T,>(feature: Features, defaultValue: T) =>
    feats.getFeatureValue(feature, defaultValue) as WidenPrimitives<T>,
}

const Context = createContext<AnalyticsBaseContextType>({
  logger: createLogger(Logger.Context.Default, {}),
  metric: noopMetric,
  metadata: {} as Metadata,
})

export function AnalyticsContext({
  children,
  metadata = {},
}: {
  children: React.ReactNode
  metadata?: MergeableMetadata
}) {
  const parentContext = useContext(Context)
  const childContext = useMemo<AnalyticsBaseContextType>(() => {
    return {
      ...parentContext,
      metadata: {
        ...parentContext.metadata,
        ...metadata,
      },
    }
  }, [parentContext, metadata])

  return <Context.Provider value={childContext}>{children}</Context.Provider>
}

export function AnalyticsFeaturesContext({
  children,
}: {
  children: React.ReactNode
}) {
  const parentContext = useContext(Context)
  const childContext = useMemo<AnalyticsContextType>(() => {
    return {
      ...parentContext,
      features: STATIC_FEATURES,
    }
  }, [parentContext])

  return <Context.Provider value={childContext}>{children}</Context.Provider>
}

export function useAnalyticsBase() {
  return useContext(Context)
}

export function useAnalytics() {
  const ctx = useContext(Context)
  if (!('features' in ctx)) {
    throw new Error(
      'useAnalytics must be used within an AnalyticsFeaturesContext',
    )
  }
  return ctx as AnalyticsContextType
}
