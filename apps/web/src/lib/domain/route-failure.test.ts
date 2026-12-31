import { describe, expect, it } from "bun:test"
import { ApiError } from "@pupitre/api/client"
import { routeFailureKind } from "@/lib/domain/route-failure"

function refusal(status: number, code: string) {
  return new ApiError(status, { error: { code, message: "said" } }, "said")
}

const STALE_CHUNK = new TypeError(
  "Failed to fetch dynamically imported module: https://app/assets/a.js"
)

describe("routeFailureKind", () => {
  it("tells a missing page from a refused one", () => {
    expect(routeFailureKind(refusal(404, "not_found"), true)).toBe("missing")
    expect(routeFailureKind(refusal(403, "forbidden"), true)).toBe("refused")
  })

  it("recognizes a page whose code was replaced by a deployment", () => {
    expect(routeFailureKind(STALE_CHUNK, true)).toBe("outdated")
    expect(
      routeFailureKind(new Error("Importing a module script failed."), true)
    ).toBe("outdated")
  })

  it("tells a platform out of reach from a reader without a network", () => {
    const failed = new TypeError("Failed to fetch")

    expect(routeFailureKind(failed, true)).toBe("unreachable")
    expect(routeFailureKind(new ApiError(503, failed, "503"), true)).toBe(
      "unreachable"
    )
    expect(routeFailureKind(failed, false)).toBe("offline")
    expect(routeFailureKind(STALE_CHUNK, false)).toBe("offline")
  })

  it("keeps the rest for our own breakage, even without a network", () => {
    expect(routeFailureKind(refusal(500, "internal"), true)).toBe("broken")
    expect(routeFailureKind(new Error("x is undefined"), false)).toBe("broken")
    expect(routeFailureKind("a string", true)).toBe("broken")
  })
})
