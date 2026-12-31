import { describe, expect, it } from "bun:test"
import { Elysia, t } from "elysia"
import { unionEnum } from "./union-enum"

const app = new Elysia({ aot: false, normalize: "typebox" }).post(
  "/",
  ({ body }) => body,
  {
    body: t.Object({
      arch: unionEnum(["amd64", "arm64"]),
      channel: t.Optional(unionEnum(["stable", "beta"])),
      direction: unionEnum(["asc", "desc"], { default: "desc" }),
    }),
  }
)

function post(body: unknown) {
  return app.handle(
    new Request("http://localhost/", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    })
  )
}

describe("unionEnum", () => {
  it("leaves an omitted optional field absent and applies a stated default", async () => {
    const response = await post({ arch: "arm64" })

    expect(response.status).toBe(200)
    expect(await response.json()).toEqual({ arch: "arm64", direction: "desc" })
  })

  it("refuses a body that omits a required field", async () => {
    expect((await post({})).status).toBe(422)
  })

  it("refuses a value outside the list", async () => {
    expect((await post({ arch: "riscv" })).status).toBe(422)
  })
})
