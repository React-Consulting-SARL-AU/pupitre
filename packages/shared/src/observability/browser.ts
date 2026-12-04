import { CLIENT_ERROR_CONTEXT_KEYS, CLIENT_ERROR_TAG_KEYS } from "./allowlists"
import {
  anonymizeEvent,
  anonymizePath,
  createAnonymousSessionId,
  type TAnonymizableEvent,
} from "./anonymize"
import { ERROR_TUNNEL_PATH } from "./tunnel"

interface TIntegration {
  name: string
}

interface TEventHint {
  originalException?: unknown
}

export interface TBrowserErrorOptionsInput {
  dsn: string
  front: string
  isDiscarded?: (hint: TEventHint) => boolean
  release?: string | null
  tunnel?: string
}

// Chrome reports a ResizeObserver callback that resizes its own target as an uncaught error; it is benign.
const BENIGN_ERROR_PREFIXES = ["ResizeObserver loop"] as const

const DROPPED_INTEGRATIONS = new Set([
  "Breadcrumbs",
  "BrowserSession",
  "Console",
  "ConversationId",
])

function isBenignMessage(value: unknown): boolean {
  return (
    typeof value === "string" &&
    BENIGN_ERROR_PREFIXES.some((prefix) => value.startsWith(prefix))
  )
}

export function isApiRefusal(error: unknown): boolean {
  if (typeof error !== "object" || error === null || !("status" in error)) {
    return false
  }

  const { status } = error as { status: unknown }

  return typeof status === "number" && status >= 400 && status < 500
}

function isBenignEvent(event: TAnonymizableEvent): boolean {
  const messages = [
    event.message,
    ...(event.exception?.values ?? []).map((exception) => exception.value),
  ]

  return messages.some(isBenignMessage)
}

function anonymizeBrowserEvent<TEvent extends TAnonymizableEvent>(
  event: TEvent,
  sessionId: string
): TEvent {
  const pathname = event.extra?.pathname

  if (typeof pathname === "string") {
    event.extra = { ...event.extra, pathname: anonymizePath(pathname) }
  }

  return anonymizeEvent(event, {
    allowedContextKeys: CLIENT_ERROR_CONTEXT_KEYS,
    allowedTagKeys: CLIENT_ERROR_TAG_KEYS,
    sessionId,
  })
}

// Plain options for `init` of @sentry/browser (or @sentry/react): reports go through the same-origin tunnel.
export function browserErrorOptions({
  dsn,
  front,
  isDiscarded,
  release,
  tunnel = ERROR_TUNNEL_PATH,
}: TBrowserErrorOptionsInput) {
  const sessionId = createAnonymousSessionId()

  return {
    beforeBreadcrumb: () => null,
    beforeSend: <TEvent extends TAnonymizableEvent>(
      event: TEvent,
      hint: TEventHint
    ): TEvent | null => {
      if (
        isApiRefusal(hint.originalException) ||
        isDiscarded?.(hint) ||
        isBenignEvent(event)
      ) {
        return null
      }

      return anonymizeBrowserEvent(event, sessionId)
    },
    dataCollection: {
      cookies: false,
      httpBodies: [],
      httpHeaders: false,
      urlQueryParams: false,
      userInfo: false,
    },
    dsn,
    environment: "production",
    initialScope: {
      tags: { front },
      user: { id: sessionId },
    },
    integrations: <TItem extends TIntegration>(defaults: TItem[]) =>
      defaults.filter(
        (integration) => !DROPPED_INTEGRATIONS.has(integration.name)
      ),
    maxBreadcrumbs: 0,
    ...(release ? { release } : {}),
    tunnel,
  }
}
