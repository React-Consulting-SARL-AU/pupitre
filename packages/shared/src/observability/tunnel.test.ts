import { describe, expect, test } from "bun:test"
import {
  handleErrorTunnel,
  parseEnvelope,
  parseTunnelDsns,
  prepareForward,
  tunnelTarget,
} from "./tunnel"

const DSN = "https://publickey@o1234.ingest.de.sentry.io/1"
const SESSION_ID = "0123456789abcdef"
const CHROME_UA =
  "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.7390.54 Safari/537.36"

const encoder = new TextEncoder()
const decoder = new TextDecoder()

function envelope(
  header: Record<string, unknown>,
  items: [Record<string, unknown>, string][]
): Uint8Array {
  const lines = [JSON.stringify(header)]

  for (const [itemHeader, payload] of items) {
    lines.push(JSON.stringify(itemHeader), payload)
  }

  return encoder.encode(lines.join("\n"))
}

function errorEvent(overrides: Record<string, unknown> = {}): string {
  return JSON.stringify({
    breadcrumbs: [
      {
        category: "navigation",
        message: "/dashboard/clients/cm1abcdefghijklmnopqrstu",
      },
      { category: "session", message: "refreshed" },
    ],
    exception: {
      values: [{ type: "Error", value: "No member jane@example.com" }],
    },
    extra: { fileName: "Facture Dupont.pdf", pathname: "/dashboard" },
    request: {
      headers: { "User-Agent": CHROME_UA },
      url: "https://www.example.com/dashboard/invoices/cm1abcdefghijklmnopqrstu?tab=lines",
    },
    tags: { front: "app", organization_id: "org_1" },
    user: {
      email: "jane@example.com",
      id: SESSION_ID,
      ip_address: "203.0.113.9",
    },
    ...overrides,
  })
}

function forwardedEvents(body: Uint8Array): Record<string, unknown>[] {
  const parsed = parseEnvelope(body)

  return (parsed?.items ?? []).map((item) =>
    JSON.parse(decoder.decode(item.payload))
  )
}

describe("parseEnvelope", () => {
  test("reads items delimited by newlines", () => {
    const parsed = parseEnvelope(
      envelope({ dsn: DSN }, [[{ type: "event" }, '{"message":"a"}']])
    )

    expect(parsed?.header).toEqual({ dsn: DSN })
    expect(parsed?.items).toHaveLength(1)
    expect(decoder.decode(parsed?.items[0]?.payload)).toBe('{"message":"a"}')
  })

  test("reads a payload by its declared byte length, newlines and multibyte text included", () => {
    const payload = '{"message":"é\\nà"}\n'
    const length = encoder.encode(payload).length
    const body = encoder.encode(
      `${JSON.stringify({ dsn: DSN })}\n${JSON.stringify({ type: "attachment", length })}\n${payload}\n${JSON.stringify({ type: "event" })}\n{"message":"b"}`
    )

    const parsed = parseEnvelope(body)

    expect(parsed?.items.map((item) => item.header.type)).toEqual([
      "attachment",
      "event",
    ])
    expect(decoder.decode(parsed?.items[0]?.payload)).toBe(payload)
  })

  test("refuses a malformed header or a length past the end", () => {
    expect(parseEnvelope(encoder.encode("not json\n{}"))).toBeNull()
    expect(
      parseEnvelope(
        envelope({ dsn: DSN }, [[{ type: "event", length: 999 }, "{}"]])
      )
    ).toBeNull()
  })
})

describe("tunnelTarget", () => {
  test("derives the project's envelope endpoint and public key", () => {
    expect(tunnelTarget(DSN)).toEqual({
      publicKey: "publickey",
      url: "https://o1234.ingest.de.sentry.io/api/1/envelope/",
    })
  })

  test("refuses a DSN without key or project, or over plain http", () => {
    expect(tunnelTarget("https://host.example/1")).toBeNull()
    expect(tunnelTarget("https://key@host.example/")).toBeNull()
    expect(tunnelTarget("http://key@host.example/1")).toBeNull()
  })

  test("parses the comma-separated allowlist", () => {
    expect([...parseTunnelDsns(` ${DSN} ,,https://k@h/2`)]).toEqual([
      DSN,
      "https://k@h/2",
    ])
    expect(parseTunnelDsns(undefined).size).toBe(0)
  })
})

describe("prepareForward", () => {
  const allowedDsns = new Set([DSN])

  test("relays nothing for a DSN outside the allowlist", () => {
    const body = envelope({ dsn: "https://other@evil.example/9" }, [
      [{ type: "event" }, errorEvent()],
    ])

    expect(
      prepareForward({ allowedDsns, body, userAgent: CHROME_UA })
    ).toBeNull()
  })

  test("relays nothing when the envelope holds no error event", () => {
    const body = envelope({ dsn: DSN }, [
      [{ type: "session" }, '{"sid":"x"}'],
      [{ type: "client_report" }, "{}"],
    ])

    expect(
      prepareForward({ allowedDsns, body, userAgent: CHROME_UA })
    ).toBeNull()
  })

  test("keeps only the event items and rebuilds a minimal envelope header", () => {
    const body = envelope(
      {
        dsn: DSN,
        event_id: "abc",
        sdk: { name: "sentry.javascript.browser", version: "10.0.0" },
        trace: { transaction: "/dashboard/clients/cm1abcdefghijklmnopqrstu" },
      },
      [
        [{ type: "session" }, '{"sid":"x"}'],
        [{ type: "event" }, errorEvent()],
      ]
    )

    const forwarded = prepareForward({
      allowedDsns,
      body,
      userAgent: CHROME_UA,
    })
    const parsed = parseEnvelope(forwarded?.body ?? new Uint8Array())

    expect(forwarded?.target.url).toBe(
      "https://o1234.ingest.de.sentry.io/api/1/envelope/"
    )
    expect(parsed?.header).toEqual({
      dsn: DSN,
      event_id: "abc",
      sdk: { name: "sentry.javascript.browser", version: "10.0.0" },
    })
    expect(parsed?.items.map((item) => item.header.type)).toEqual(["event"])
  })

  test("re-anonymizes the event and swaps the user agent for coarse contexts", () => {
    const body = envelope({ dsn: DSN }, [[{ type: "event" }, errorEvent()]])

    const forwarded = prepareForward({
      allowedDsns,
      allowlists: { keptBreadcrumbCategories: new Set(["session"]) },
      body,
      userAgent: CHROME_UA,
    })
    const [event] = forwardedEvents(forwarded?.body ?? new Uint8Array())
    const sent = JSON.stringify(event)

    expect(event?.user).toEqual({ id: SESSION_ID })
    expect(event?.request).toEqual({
      url: "https://www.example.com/dashboard/invoices/:id",
    })
    expect(event?.tags).toEqual({ front: "app" })
    expect(event?.extra).toEqual({ pathname: "/dashboard" })
    expect(event?.breadcrumbs).toEqual([
      { category: "session", message: "refreshed" },
    ])
    expect(event?.contexts).toEqual({
      browser: { name: "Chrome", version: "141" },
      os: { name: "Windows", version: "10" },
    })
    expect(sent).not.toContain("jane@example.com")
    expect(sent).not.toContain("203.0.113.9")
    expect(sent).not.toContain("Dupont")
    expect(sent).not.toContain("org_1")
    expect(sent).not.toContain("AppleWebKit")
  })

  test("drops a user id that is not an anonymous session id", () => {
    const body = envelope({ dsn: DSN }, [
      [{ type: "event" }, errorEvent({ user: { id: "user_42" } })],
    ])

    const forwarded = prepareForward({ allowedDsns, body, userAgent: null })
    const [event] = forwardedEvents(forwarded?.body ?? new Uint8Array())

    expect(event?.user).toEqual({})
  })

  test("keeps the operating system the mobile SDK reported", () => {
    const body = envelope({ dsn: DSN }, [
      [
        { type: "event" },
        errorEvent({
          contexts: {
            device: { id: "device-uuid", model: "iPhone16,1" },
            os: { name: "iOS", version: "26.0" },
          },
        }),
      ],
    ])

    const forwarded = prepareForward({
      allowedDsns,
      body,
      userAgent: "ReactBox/412 CFNetwork/3826 Darwin/25.0.0",
    })
    const [event] = forwardedEvents(forwarded?.body ?? new Uint8Array())

    expect(event?.contexts).toEqual({
      device: { model: "iPhone16,1" },
      os: { name: "iOS", version: "26.0" },
    })
  })
})

describe("handleErrorTunnel", () => {
  test("always answers 200 and forwards only when enabled", async () => {
    const pending: Promise<unknown>[] = []
    const request = () =>
      new Request("https://example.com/api/telemetry/errors", {
        body: "{}\n",
        method: "POST",
      })

    const disabled = await handleErrorTunnel(request(), {
      allowedDsns: DSN,
      enabled: false,
      waitUntil: (promise: Promise<unknown>) => pending.push(promise),
    })
    const invalid = await handleErrorTunnel(request(), {
      allowedDsns: DSN,
      enabled: true,
      waitUntil: (promise: Promise<unknown>) => pending.push(promise),
    })

    expect(disabled.status).toBe(200)
    expect(invalid.status).toBe(200)
    expect(pending).toHaveLength(0)
  })
})
