import { describe, expect, it, spyOn } from "bun:test"
import { withFallbackPage } from "@/lib/fallback-page"

const REFERENCE_RE = /500 · [0-9a-f]{12}/

function browse(path: string, headers: Record<string, string> = {}) {
  return new Request(`https://app.pupitre.studio${path}`, {
    headers: { accept: "text/html,*/*", ...headers },
  })
}

function crash(): never {
  throw new Error("D1_ERROR: secret detail")
}

async function silently<T>(run: () => Promise<T>): Promise<T> {
  const logged = spyOn(console, "error").mockImplementation(() => undefined)

  try {
    return await run()
  } finally {
    logged.mockRestore()
  }
}

describe("withFallbackPage", () => {
  it("answers a crash with a readable page that keeps the detail to itself", async () => {
    const response = await silently(() =>
      withFallbackPage(browse("/status"), crash)
    )
    const page = await response.text()

    expect(response.status).toBe(500)
    expect(response.headers.get("content-type")).toContain("text/html")
    expect(response.headers.get("cache-control")).toBe("no-store")
    expect(page).toContain("Something broke on our side.")
    expect(page).toMatch(REFERENCE_RE)
    expect(page).not.toContain("secret detail")
  })

  it("speaks the browser's language", async () => {
    const response = await silently(() =>
      withFallbackPage(browse("/", { "accept-language": "fr-FR" }), crash)
    )

    expect(await response.text()).toContain('<html lang="fr">')
  })

  it("gives a body to an address the server could not read", async () => {
    const response = await withFallbackPage(
      browse("/x"),
      () => new Response(null, { status: 400 })
    )

    expect(response.status).toBe(400)
    expect(await response.text()).toContain("Nothing at this address")
  })

  it("leaves a rendered page alone, whatever its status", async () => {
    const rendered = new Response("<p>404</p>", {
      headers: { "content-type": "text/html" },
      status: 500,
    })

    expect(await withFallbackPage(browse("/x"), () => rendered)).toBe(rendered)
  })

  it("never answers a program with a page", async () => {
    const refused = new Response(null, { status: 500 })
    const asked = new Request("https://app.pupitre.studio/x")

    expect(await withFallbackPage(asked, () => refused)).toBe(refused)
    expect(
      await withFallbackPage(browse("/api/auth/get-session"), () => refused)
    ).toBe(refused)
    await expect(withFallbackPage(asked, crash)).rejects.toThrow("D1_ERROR")
  })
})
