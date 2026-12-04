const ID_SEGMENT_PLACEHOLDER = ":id"

const UUID_RE = /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/gi
const CUID_RE = /\bc[a-z0-9]{20,}\b/g
const EMAIL_RE = /[\w.%+-]+@[\w.-]+\.[a-z]{2,}/gi
const IBAN_RE = /\b[A-Z]{2}\d{2}(?:\s?[A-Z0-9]){10,30}\b/g
const PHONE_RE = /(?:\+|\b00)\d[\d\s.-]{7,}\d|\b0[5-7](?:[\s.-]?\d{2}){4}\b/g
const LONG_NUMBER_RE = /\b\d{6,}\b/g
const URL_RE = /\bhttps?:\/\/[^\s"'<>)]+/gi

const NUMERIC_SEGMENT_RE = /^\d+$/
const OPAQUE_SEGMENT_RE = /^(?=.*\d)(?=.*[a-z])[\w-]{16,}$/i
const UUID_SEGMENT_RE = new RegExp(`^${UUID_RE.source}$`, "i")
const CUID_SEGMENT_RE = /^c[a-z0-9]{20,}$/

// Stack frames point at our own bundles: their paths must stay readable for source maps.
const ASSET_PATH_RE = /\.(?:m?js|map|css)$/

export const ANONYMOUS_SESSION_ID_LENGTH = 16

function isIdentifierSegment(segment: string): boolean {
  if (segment === "") {
    return false
  }

  const decoded = safeDecode(segment)

  return (
    NUMERIC_SEGMENT_RE.test(decoded) ||
    UUID_SEGMENT_RE.test(decoded) ||
    CUID_SEGMENT_RE.test(decoded) ||
    decoded.includes("@") ||
    OPAQUE_SEGMENT_RE.test(decoded)
  )
}

function safeDecode(segment: string): string {
  try {
    return decodeURIComponent(segment)
  } catch {
    return segment
  }
}

export function anonymizePath(pathname: string): string {
  return pathname
    .split("/")
    .map((segment) =>
      isIdentifierSegment(segment) ? ID_SEGMENT_PLACEHOLDER : segment
    )
    .join("/")
}

export function anonymizeUrl(raw: string): string {
  try {
    const url = new URL(raw, "https://placeholder.invalid")
    const path = ASSET_PATH_RE.test(url.pathname)
      ? url.pathname
      : anonymizePath(url.pathname)

    if (url.origin === "https://placeholder.invalid") {
      return path
    }

    return `${url.origin}${path}`
  } catch {
    return "[url]"
  }
}

export function anonymizeReferrer(
  raw: string | null | undefined
): string | null {
  if (!raw) {
    return null
  }

  try {
    return new URL(raw).hostname || null
  } catch {
    return null
  }
}

export function anonymizeText(text: string): string {
  return text
    .replace(URL_RE, (url) => anonymizeUrl(url))
    .replace(EMAIL_RE, "[email]")
    .replace(UUID_RE, "[id]")
    .replace(CUID_RE, "[id]")
    .replace(IBAN_RE, "[iban]")
    .replace(PHONE_RE, "[phone]")
    .replace(LONG_NUMBER_RE, "[number]")
}

export function pickAnonymousContext(
  context: Record<string, unknown> | undefined,
  allowedKeys: ReadonlySet<string>
): Record<string, string | number | boolean> {
  const picked: Record<string, string | number | boolean> = {}

  for (const [key, value] of Object.entries(context ?? {})) {
    if (!allowedKeys.has(key)) {
      continue
    }

    if (typeof value === "string") {
      picked[key] = anonymizeText(value)
    } else if (typeof value === "number" || typeof value === "boolean") {
      picked[key] = value
    }
  }

  return picked
}

// Random and held in memory only: it counts the sessions an error hits without identifying any.
export function createAnonymousSessionId(): string {
  return crypto
    .randomUUID()
    .replaceAll("-", "")
    .slice(0, ANONYMOUS_SESSION_ID_LENGTH)
}

interface TAnonymizableException {
  mechanism?: unknown
  stacktrace?: unknown
  type?: string
  value?: string
}

interface TAnonymizableBreadcrumb {
  category?: string
  message?: string
  data?: unknown
}

export interface TAnonymizableEvent {
  breadcrumbs?: TAnonymizableBreadcrumb[]
  contexts?: Record<string, unknown>
  exception?: { values?: TAnonymizableException[] }
  extra?: Record<string, unknown>
  message?: string
  request?: {
    cookies?: unknown
    data?: unknown
    env?: unknown
    headers?: unknown
    query_string?: unknown
    url?: string
  }
  server_name?: string
  tags?: Record<string, unknown>
  transaction?: string
  user?: Record<string, unknown>
}

export interface TAnonymizeEventOptions {
  allowedContextKeys: ReadonlySet<string>
  allowedTagKeys: ReadonlySet<string>
  keptBreadcrumbCategories?: ReadonlySet<string>
  sessionId: string | null
}

const KEPT_CONTEXT_NAMES = new Set([
  "app",
  "browser",
  "device",
  "expo_updates",
  "os",
  "runtime",
])
const DEVICE_IDENTIFYING_KEYS = new Set([
  "id",
  "name",
  "device_unique_identifier",
])

function anonymizeContexts(
  contexts: Record<string, unknown> | undefined
): Record<string, unknown> | undefined {
  if (!contexts) {
    return
  }

  const kept: Record<string, unknown> = {}

  for (const [name, value] of Object.entries(contexts)) {
    if (!KEPT_CONTEXT_NAMES.has(name) || typeof value !== "object" || !value) {
      continue
    }

    const copy = Object.entries(value as Record<string, unknown>)

    kept[name] =
      name === "device"
        ? Object.fromEntries(
            copy.filter(([key]) => !DEVICE_IDENTIFYING_KEYS.has(key))
          )
        : Object.fromEntries(copy)
  }

  return kept
}

export function anonymizeEvent<TEvent extends TAnonymizableEvent>(
  event: TEvent,
  options: TAnonymizeEventOptions
): TEvent {
  if (event.message) {
    event.message = anonymizeText(event.message)
  }

  for (const exception of event.exception?.values ?? []) {
    if (exception.value) {
      exception.value = anonymizeText(exception.value)
    }
  }

  if (event.transaction) {
    event.transaction = anonymizeText(event.transaction)
  }

  if (event.request) {
    event.request = event.request.url
      ? { url: anonymizeUrl(event.request.url) }
      : {}
  }

  event.user = options.sessionId ? { id: options.sessionId } : {}
  event.tags = pickAnonymousContext(event.tags, options.allowedTagKeys)
  event.extra = pickAnonymousContext(event.extra, options.allowedContextKeys)
  event.contexts = anonymizeContexts(event.contexts)

  const keptCategories = options.keptBreadcrumbCategories

  event.breadcrumbs = keptCategories
    ? (event.breadcrumbs ?? [])
        .filter((crumb) => crumb.category && keptCategories.has(crumb.category))
        .map((crumb) => ({
          category: crumb.category,
          ...(crumb.message ? { message: anonymizeText(crumb.message) } : {}),
        }))
    : []

  event.server_name = undefined

  return event
}
