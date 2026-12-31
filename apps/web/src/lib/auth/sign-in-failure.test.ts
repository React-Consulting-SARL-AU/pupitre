import { describe, expect, it } from "bun:test"
import { signInErrorUrl, signInFailureOf } from "@/lib/auth/sign-in-failure"

describe("signInFailureOf", () => {
  it("explains a link that expired or was already opened", () => {
    expect(signInFailureOf("EXPIRED_TOKEN").title).toBe("auth.failure.link")
    expect(signInFailureOf("INVALID_TOKEN").title).toBe("auth.failure.link")
  })

  it("explains what a provider sent back", () => {
    expect(signInFailureOf("access_denied").title).toBe(
      "auth.failure.cancelled"
    )
    expect(signInFailureOf("account_not_linked").title).toBe(
      "auth.failure.notLinked"
    )
  })

  it("never repeats a code it does not know", () => {
    expect(signInFailureOf("<b>call 555</b>").title).toBe(
      "auth.failure.unknown"
    )
    expect(signInFailureOf("constructor").title).toBe("auth.failure.unknown")
  })
})

describe("signInErrorUrl", () => {
  it("brings the reader back to sign-in without losing the destination", () => {
    expect(signInErrorUrl("/dashboard/servers?tab=a&b=c")).toBe(
      "/auth/sign-in?callbackURL=%2Fdashboard%2Fservers%3Ftab%3Da%26b%3Dc"
    )
  })
})
