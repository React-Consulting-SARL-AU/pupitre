import {
  SERVER_ERROR_CONTEXT_KEYS,
  SERVER_ERROR_TAG_KEYS,
  withKeys,
} from "./allowlists"
import {
  anonymizeEvent,
  anonymizePath,
  type TAnonymizableEvent,
} from "./anonymize"

export interface TServerErrorEnv {
  ENVIRONMENT?: string
  SENTRY_DSN?: string
}

export interface TServerAllowlists {
  contextKeys?: Iterable<string>
  tagKeys?: Iterable<string>
}

interface TIntegration {
  name: string
}

export interface TServerErrorOptionsInput {
  allowlists?: TServerAllowlists
  env: unknown
  release?: string | null
  service: string
}

// Console lines and outgoing URLs (presigned keys, provider calls) stay out of breadcrumbs.
const DROPPED_INTEGRATIONS = new Set(["Console", "Fetch"])

const PATH_CONTEXT_KEYS = new Set(["pathname", "route"])

export const PRIVATE_SERVER_DATA_COLLECTION: {
  cookies: false
  databaseQueryData: false
  genAI: { inputs: false; outputs: false }
  graphQL: { document: false; variables: false }
  httpBodies: never[]
  httpHeaders: false
  queues: false
  stackFrameVariables: false
  urlQueryParams: false
  userInfo: false
} = {
  cookies: false,
  databaseQueryData: false,
  genAI: { inputs: false, outputs: false },
  graphQL: { document: false, variables: false },
  httpBodies: [],
  httpHeaders: false,
  queues: false,
  stackFrameVariables: false,
  urlQueryParams: false,
  userInfo: false,
}

function serverKeys(allowlists: TServerAllowlists = {}) {
  return {
    contextKeys: withKeys(SERVER_ERROR_CONTEXT_KEYS, allowlists.contextKeys),
    tagKeys: withKeys(SERVER_ERROR_TAG_KEYS, allowlists.tagKeys),
  }
}

export function scrubServerEvent<TEvent extends TAnonymizableEvent>(
  event: TEvent,
  allowlists?: TServerAllowlists
): TEvent {
  const { contextKeys, tagKeys } = serverKeys(allowlists)

  return anonymizeEvent(event, {
    allowedContextKeys: contextKeys,
    allowedTagKeys: tagKeys,
    sessionId: null,
  })
}

export function isServerErrorTrackingEnabled(env: unknown): boolean {
  const { ENVIRONMENT, SENTRY_DSN } = (env ?? {}) as TServerErrorEnv

  return ENVIRONMENT === "production" && Boolean(SENTRY_DSN)
}

// Plain options for `withSentry` of @sentry/cloudflare: the kit stays free of SDK dependencies.
export function serverErrorOptions({
  allowlists,
  env,
  release,
  service,
}: TServerErrorOptionsInput) {
  const { ENVIRONMENT: environment, SENTRY_DSN: dsn } = (env ??
    {}) as TServerErrorEnv

  return {
    beforeSend: <TEvent extends TAnonymizableEvent>(event: TEvent) =>
      scrubServerEvent(event, allowlists),
    dataCollection: PRIVATE_SERVER_DATA_COLLECTION,
    dsn: dsn || undefined,
    enabled: isServerErrorTrackingEnabled(env),
    environment,
    initialScope: { tags: { service } },
    integrations: <TItem extends TIntegration>(defaults: TItem[]) =>
      defaults.filter(
        (integration) => !DROPPED_INTEGRATIONS.has(integration.name)
      ),
    ...(release ? { release } : {}),
  }
}

export interface TReportableContext {
  extra: Record<string, unknown>
  tags: Record<string, string | number | boolean>
}

function isTagValue(value: unknown): value is string | number | boolean {
  return (
    typeof value === "string" ||
    typeof value === "number" ||
    typeof value === "boolean"
  )
}

// Only allowlisted keys travel; a path is templated before it becomes context.
export function reportableContext(
  context: Record<string, unknown>,
  allowlists?: TServerAllowlists
): TReportableContext {
  const { contextKeys, tagKeys } = serverKeys(allowlists)
  const tags: TReportableContext["tags"] = {}
  const extra: TReportableContext["extra"] = {}

  for (const [key, value] of Object.entries(context)) {
    if (value === undefined || value === null) {
      continue
    }

    if (tagKeys.has(key) && isTagValue(value)) {
      tags[key] = value
    } else if (contextKeys.has(key)) {
      extra[key] =
        PATH_CONTEXT_KEYS.has(key) && typeof value === "string"
          ? anonymizePath(value)
          : value
    }
  }

  return { extra, tags }
}
