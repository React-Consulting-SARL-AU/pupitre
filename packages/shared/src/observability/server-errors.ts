import {
  type CloudflareOptions,
  captureException,
  type getClient,
  withScope,
  withSentry,
} from "@sentry/cloudflare"
import { buildRelease } from "./build-release"
import {
  reportableContext,
  serverErrorOptions,
  type TServerAllowlists,
} from "./server"

export type TServerService = "ppt-site" | "ppt-web"

interface TPupitreErrorEnv {
  PUPITRE_ENVIRONMENT?: string
  SENTRY_DSN?: string
}

type TExportedHandler = Parameters<typeof withSentry>[1]
type TSentryClient = ReturnType<typeof getClient>

const PUPITRE_ALLOWLISTS: TServerAllowlists = {
  tagKeys: ["error_ref"],
}

let isolateClient: TSentryClient

// A callback the runtime schedules outside the invocation's scope still reports through the isolate's client.
const isolateClientIntegration = {
  name: "IsolateClient",
  setup(client: NonNullable<TSentryClient>) {
    isolateClient = client
  },
}

function errorTrackingOptions(
  service: TServerService,
  env: unknown
): CloudflareOptions {
  const { PUPITRE_ENVIRONMENT, SENTRY_DSN } = (env ?? {}) as TPupitreErrorEnv
  const options = serverErrorOptions({
    allowlists: PUPITRE_ALLOWLISTS,
    env: { ENVIRONMENT: PUPITRE_ENVIRONMENT, SENTRY_DSN },
    release: buildRelease(),
    service,
  })

  return {
    ...options,
    integrations: <TItem extends { name: string }>(defaults: TItem[]) => [
      ...options.integrations(defaults),
      isolateClientIntegration,
    ],
  }
}

export function withErrorTracking<THandler extends TExportedHandler>(
  service: TServerService,
  handler: THandler
): THandler {
  return withSentry(
    (env: unknown) => errorTrackingOptions(service, env),
    handler
  )
}

// A no-op unless the SDK is enabled: production, with a DSN. Only allowlisted keys travel.
export function reportServerError(
  error: unknown,
  context: Record<string, unknown> = {}
): void {
  const { extra, tags } = reportableContext(context, PUPITRE_ALLOWLISTS)

  withScope((scope) => {
    if (!scope.getClient() && isolateClient) {
      scope.setClient(isolateClient)
    }

    scope.setTags(tags)
    scope.setExtras(extra)
    captureException(error)
  })
}
