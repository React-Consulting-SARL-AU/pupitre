import { afterEach, describe, expect, it } from "bun:test"
import { ApiError } from "@pupitre/api/client"
import type { ReactElement } from "react"
import { FailureScreen } from "@/components/error/failure-screen"
import { NotFoundScreen } from "@/components/error/not-found-screen"
import { render, withRouter } from "@/testing/render"

const mounted: (() => void)[] = []

function reset() {
  // the router resets its boundary; these tests only read the screen
}

async function show(element: ReactElement): Promise<HTMLElement> {
  const view = await render(withRouter(element))

  mounted.push(view.unmount)

  return view.container
}

afterEach(() => {
  for (const unmount of mounted.splice(0)) {
    unmount()
  }
})

describe("NotFoundScreen", () => {
  it("names the page, offers the console, the status and the support", async () => {
    const screen = await show(<NotFoundScreen />)
    const links = [...screen.querySelectorAll("a")].map((link) =>
      link.getAttribute("href")
    )

    expect(screen.querySelector("h1")?.textContent).toBe(
      "Nothing at this address"
    )
    expect(links).toEqual([
      "/dashboard",
      "/status",
      "mailto:support@pupitre.studio",
    ])
  })
})

describe("FailureScreen", () => {
  it("says it is our fault without repeating the error", async () => {
    const screen = await show(
      <FailureScreen error={new Error("x is undefined")} reset={reset} />
    )

    expect(screen.textContent).toContain("Something broke on our side.")
    expect(screen.textContent).toContain("Try again")
    expect(screen.textContent).not.toContain("x is undefined")
  })

  it("offers to reload when a deployment replaced the page", async () => {
    const screen = await show(
      <FailureScreen
        error={new TypeError("Failed to fetch dynamically imported module: a")}
        reset={reset}
      />
    )

    expect(screen.textContent).toContain("Pupitre has just been updated.")
    expect(screen.textContent).toContain("Reload the page")
  })

  it("shows the missing page for a missing record", async () => {
    const screen = await show(
      <FailureScreen error={new ApiError(404, null, "404")} reset={reset} />
    )

    expect(screen.textContent).toContain("Nothing at this address")
  })
})
