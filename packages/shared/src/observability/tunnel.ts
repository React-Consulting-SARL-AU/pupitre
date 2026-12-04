import { CLIENT_ERROR_CONTEXT_KEYS, CLIENT_ERROR_TAG_KEYS } from "./allowlists"
import {
  ANONYMOUS_SESSION_ID_LENGTH,
  anonymizeEvent,
  type TAnonymizableEvent,
} from "./anonymize"
import { coarseUserAgent } from "./user-agent"

type TJsonObject = Record<string, unknown>

export interface TEnvelopeItem {
  header: TJsonObject
  payload: Uint8Array
}

export interface TEnvelope {
  header: TJsonObject
  items: TEnvelopeItem[]
}

export interface TTunnelTarget {
  publicKey: string
  url: string
}

export interface TForwardedEnvelope {
  body: Uint8Array<ArrayBuffer>
  target: TTunnelTarget
}

export const MAX_ERROR_ENVELOPE_BYTES = 200 * 1024

const NEWLINE = 0x0a
const SESSION_ID_RE = new RegExp(`^[0-9a-f]{${ANONYMOUS_SESSION_ID_LENGTH}}$`)

const encoder = new TextEncoder()
const decoder = new TextDecoder()

function parseJsonObject(bytes: Uint8Array): TJsonObject | null {
  try {
    const value: unknown = JSON.parse(decoder.decode(bytes))

    return typeof value === "object" && value !== null && !Array.isArray(value)
      ? (value as TJsonObject)
      : null
  } catch {
    return null
  }
}

function lineEnd(bytes: Uint8Array, from: number): number {
  const index = bytes.indexOf(NEWLINE, from)

  return index === -1 ? bytes.length : index
}

export function parseEnvelope(bytes: Uint8Array): TEnvelope | null {
  const headerEnd = lineEnd(bytes, 0)
  const header = parseJsonObject(bytes.subarray(0, headerEnd))

  if (!header) {
    return null
  }

  const items: TEnvelopeItem[] = []
  let offset = headerEnd + 1

  while (offset < bytes.length) {
    const itemHeaderEnd = lineEnd(bytes, offset)
    const itemHeader = parseJsonObject(bytes.subarray(offset, itemHeaderEnd))

    if (!itemHeader) {
      if (itemHeaderEnd === offset) {
        offset += 1
        continue
      }

      return null
    }

    offset = itemHeaderEnd + 1

    const { length } = itemHeader
    let payloadEnd: number

    if (typeof length === "number") {
      payloadEnd = offset + length

      if (
        !Number.isInteger(length) ||
        length < 0 ||
        payloadEnd > bytes.length
      ) {
        return null
      }
    } else {
      payloadEnd = lineEnd(bytes, offset)
    }

    items.push({
      header: itemHeader,
      payload: bytes.subarray(offset, payloadEnd),
    })
    offset = payloadEnd + 1
  }

  return { header, items }
}

export function parseTunnelDsns(raw: string | undefined): Set<string> {
  return new Set(
    (raw ?? "")
      .split(",")
      .map((dsn) => dsn.trim())
      .filter(Boolean)
  )
}

export function tunnelTarget(dsn: string): TTunnelTarget | null {
  try {
    const url = new URL(dsn)
    const segments = url.pathname.split("/").filter(Boolean)
    const projectId = segments.pop()

    if (!(url.username && projectId && url.protocol === "https:")) {
      return null
    }

    const prefix = segments.length > 0 ? `/${segments.join("/")}` : ""

    return {
      publicKey: url.username,
      url: `${url.origin}${prefix}/api/${projectId}/envelope/`,
    }
  } catch {
    return null
  }
}

function sessionIdOf(event: TAnonymizableEvent): string | null {
  const id = event.user?.id

  return typeof id === "string" && SESSION_ID_RE.test(id) ? id : null
}

export interface TTunnelAllowlists {
  contextKeys?: ReadonlySet<string>
  keptBreadcrumbCategories?: ReadonlySet<string>
  tagKeys?: ReadonlySet<string>
}

export function anonymizeTunnelEvent(
  event: TAnonymizableEvent,
  userAgent: string | null,
  allowlists: TTunnelAllowlists = {}
): TAnonymizableEvent {
  const anonymized = anonymizeEvent(event, {
    allowedContextKeys: allowlists.contextKeys ?? CLIENT_ERROR_CONTEXT_KEYS,
    allowedTagKeys: allowlists.tagKeys ?? CLIENT_ERROR_TAG_KEYS,
    keptBreadcrumbCategories: allowlists.keptBreadcrumbCategories,
    sessionId: sessionIdOf(event),
  })
  const { browser, os } = coarseUserAgent(userAgent)
  const contexts = { ...anonymized.contexts }

  if (browser) {
    contexts.browser = browser
  }

  if (os && !contexts.os) {
    contexts.os = os
  }

  anonymized.contexts = contexts

  return anonymized
}

function concat(chunks: Uint8Array[]): Uint8Array<ArrayBuffer> {
  const body = new Uint8Array(
    chunks.reduce((total, chunk) => total + chunk.length, 0)
  )
  let offset = 0

  for (const chunk of chunks) {
    body.set(chunk, offset)
    offset += chunk.length
  }

  return body
}

function rebuiltHeader(header: TJsonObject, dsn: string): TJsonObject {
  const kept: TJsonObject = { dsn }

  if (typeof header.event_id === "string") {
    kept.event_id = header.event_id
  }

  if (typeof header.sent_at === "string") {
    kept.sent_at = header.sent_at
  }

  if (typeof header.sdk === "object" && header.sdk !== null) {
    const { name, version } = header.sdk as TJsonObject
    kept.sdk = { name, version }
  }

  return kept
}

export function prepareForward(input: {
  allowedDsns: ReadonlySet<string>
  allowlists?: TTunnelAllowlists
  body: Uint8Array
  userAgent: string | null
}): TForwardedEnvelope | null {
  const envelope = parseEnvelope(input.body)
  const dsn = envelope?.header.dsn

  if (!(envelope && typeof dsn === "string" && input.allowedDsns.has(dsn))) {
    return null
  }

  const target = tunnelTarget(dsn)
  if (!target) {
    return null
  }

  const chunks: Uint8Array[] = [
    encoder.encode(JSON.stringify(rebuiltHeader(envelope.header, dsn))),
  ]

  for (const item of envelope.items) {
    if (item.header.type !== "event") {
      continue
    }

    const event = parseJsonObject(item.payload)
    if (!event) {
      continue
    }

    const payload = encoder.encode(
      JSON.stringify(
        anonymizeTunnelEvent(
          event as TAnonymizableEvent,
          input.userAgent,
          input.allowlists
        )
      )
    )
    const itemHeader = {
      content_type: "application/json",
      length: payload.length,
      type: "event",
    }

    chunks.push(encoder.encode(`\n${JSON.stringify(itemHeader)}\n`), payload)
  }

  if (chunks.length === 1) {
    return null
  }

  return { body: concat(chunks), target }
}

export async function forwardEnvelope(
  forwarded: TForwardedEnvelope
): Promise<void> {
  const response = await fetch(forwarded.target.url, {
    body: forwarded.body,
    headers: {
      "Content-Type": "application/x-sentry-envelope",
      "X-Sentry-Auth": `Sentry sentry_version=7, sentry_key=${forwarded.target.publicKey}, sentry_client=rc-kit-tunnel/1.0`,
    },
    method: "POST",
  })

  await response.body?.cancel().catch(() => undefined)
}

export async function readCappedBody(
  request: Request,
  maxBytes: number
): Promise<Uint8Array | null> {
  const declared = Number(request.headers.get("content-length") ?? 0)
  if (declared > maxBytes || !request.body) {
    return null
  }

  const reader = request.body.getReader()
  const chunks: Uint8Array[] = []
  let size = 0

  for (;;) {
    const { done, value } = await reader.read()
    if (done) {
      break
    }

    size += value.byteLength
    if (size > maxBytes) {
      await reader.cancel().catch(() => undefined)
      return null
    }

    chunks.push(value)
  }

  const body = new Uint8Array(size)
  let offset = 0

  for (const chunk of chunks) {
    body.set(chunk, offset)
    offset += chunk.byteLength
  }

  return body
}

export const ERROR_TUNNEL_PATH = "/api/telemetry/errors"

export interface TErrorTunnelOptions {
  allowedDsns: string | undefined
  allowlists?: TTunnelAllowlists
  enabled: boolean
  waitUntil: (promise: Promise<unknown>) => void
}

// Always 200: an error report must never become a second error on the client.
export async function handleErrorTunnel(
  request: Request,
  options: TErrorTunnelOptions
): Promise<Response> {
  const accepted = new Response(null, { status: 200 })

  if (!options.enabled || request.method !== "POST") {
    return accepted
  }

  const body = await readCappedBody(request, MAX_ERROR_ENVELOPE_BYTES)
  if (!body) {
    return accepted
  }

  const forwarded = prepareForward({
    allowedDsns: parseTunnelDsns(options.allowedDsns),
    allowlists: options.allowlists,
    body,
    userAgent: request.headers.get("user-agent"),
  })

  if (forwarded) {
    options.waitUntil(forwardEnvelope(forwarded).catch(() => undefined))
  }

  return accepted
}
