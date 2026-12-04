import { describe, expect, it } from "bun:test"
import {
  anonymizeEvent,
  anonymizePath,
  anonymizeReferrer,
  anonymizeText,
  anonymizeUrl,
  createAnonymousSessionId,
  type TAnonymizableEvent,
} from "./anonymize"

describe("anonymizePath", () => {
  it("templates identifier segments and keeps route words", () => {
    expect(
      anonymizePath(
        "/dashboard/clients/cm1x2y3z4a5b6c7d8e9f0g1h/invoices/42/edit"
      )
    ).toBe("/dashboard/clients/:id/invoices/:id/edit")
    expect(anonymizePath("/s/3f2b8c1e-9a4d-4e5f-8b6a-1c2d3e4f5a6b")).toBe(
      "/s/:id"
    )
    expect(anonymizePath("/fr/legal/privacy")).toBe("/fr/legal/privacy")
  })

  it("hides an e-mail used as a segment", () => {
    expect(anonymizePath("/u/jane.doe%40example.com")).toBe("/u/:id")
  })
})

describe("anonymizeUrl", () => {
  it("drops the query string and fragment", () => {
    expect(
      anonymizeUrl("https://www.example.com/dashboard/vault/123?q=jane#x")
    ).toBe("https://www.example.com/dashboard/vault/:id")
  })

  it("keeps bundle paths intact for source maps", () => {
    expect(
      anonymizeUrl(
        "https://www.example.com/_app/assets/index-a1b2c3d4e5f6g7h8.js"
      )
    ).toBe("https://www.example.com/_app/assets/index-a1b2c3d4e5f6g7h8.js")
  })
})

describe("anonymizeReferrer", () => {
  it("keeps the host only", () => {
    expect(anonymizeReferrer("https://www.google.com/search?q=jane")).toBe(
      "www.google.com"
    )
    expect(anonymizeReferrer("")).toBeNull()
  })
})

describe("anonymizeText", () => {
  it("masks personal data inside free text", () => {
    expect(
      anonymizeText(
        "Failed for jane@example.com IBAN MA64011519000001205000534921 tel +212 6 14 28 58 00 order 1234567"
      )
    ).toBe("Failed for [email] IBAN [iban] tel [phone] order [number]")
  })
})

describe("anonymizeEvent", () => {
  it("keeps only allowed tags, an anonymous session and no request details", () => {
    const event = anonymizeEvent(
      {
        breadcrumbs: [
          { category: "ui.click", message: "button Jane" },
          { category: "session", message: "bootstrap.session.absent" },
        ],
        contexts: { device: { id: "abc", model: "iPhone16,1" }, cloud: {} },
        exception: { values: [{ value: "No user jane@example.com" }] },
        extra: { fileName: "salaire-jane.pdf", route: "/v1/invoices/:id" },
        request: {
          headers: { cookie: "x" },
          query_string: "q=1",
          url: "https://www.example.com/dashboard/clients/123",
        },
        server_name: "edge",
        tags: { organization_id: "org_1", surface: "api" },
        user: { email: "jane@example.com", id: "user_1" },
      },
      {
        allowedContextKeys: new Set(["route"]),
        allowedTagKeys: new Set(["surface"]),
        keptBreadcrumbCategories: new Set(["session"]),
        sessionId: "s1",
      }
    )

    expect(event as TAnonymizableEvent).toEqual({
      breadcrumbs: [
        { category: "session", message: "bootstrap.session.absent" },
      ],
      contexts: { device: { model: "iPhone16,1" } },
      exception: { values: [{ value: "No user [email]" }] },
      extra: { route: "/v1/invoices/:id" },
      request: { url: "https://www.example.com/dashboard/clients/:id" },
      tags: { surface: "api" },
      user: { id: "s1" },
    })
  })
})

describe("createAnonymousSessionId", () => {
  it("is random", () => {
    expect(createAnonymousSessionId()).not.toBe(createAnonymousSessionId())
  })
})
