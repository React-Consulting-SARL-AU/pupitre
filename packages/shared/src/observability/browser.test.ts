import { describe, expect, test } from "bun:test"
import type { TAnonymizableEvent } from "./anonymize"
import { browserErrorOptions } from "./browser"

const DSN = "https://public@o1.ingest.de.sentry.io/2"
const SESSION_ID_RE = /^[0-9a-f]{16}$/

describe("browserErrorOptions", () => {
  test("sends through the same-origin tunnel with an anonymous session", () => {
    const options = browserErrorOptions({ dsn: DSN, front: "web" })

    expect(options.tunnel).toBe("/api/telemetry/errors")
    expect(options.initialScope.tags).toEqual({ front: "web" })
    expect(options.initialScope.user.id).toMatch(SESSION_ID_RE)
  })

  test("drops API refusals, benign browser noise and discarded errors", () => {
    const options = browserErrorOptions({
      dsn: DSN,
      front: "admin",
      isDiscarded: (hint) => hint.originalException === "stale",
    })

    expect(
      options.beforeSend({}, { originalException: { status: 403 } })
    ).toBeNull()
    expect(
      options.beforeSend({ message: "ResizeObserver loop completed" }, {})
    ).toBeNull()
    expect(options.beforeSend({}, { originalException: "stale" })).toBeNull()
  })

  test("anonymizes what it keeps", () => {
    const options = browserErrorOptions({ dsn: DSN, front: "admin" })
    const raw: TAnonymizableEvent = {
      extra: { pathname: "/clients/123", token: "secret" },
      message: "Cannot load jane@example.com",
      tags: { front: "admin", user_email: "jane@example.com" },
    }
    const event = options.beforeSend(raw, {})

    expect(event?.message).toBe("Cannot load [email]")
    expect(event?.extra).toEqual({ pathname: "/clients/:id" })
    expect(event?.tags).toEqual({ front: "admin" })
    expect(event?.user).toEqual({ id: options.initialScope.user.id })
  })
})
