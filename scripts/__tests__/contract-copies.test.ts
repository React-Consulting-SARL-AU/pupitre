import { describe, expect, it } from "bun:test"
import { readFileSync } from "node:fs"
import path from "node:path"
import { CREDENTIAL_COMMANDS as ELECTRON_CREDENTIAL_COMMANDS } from "../../apps/desktop/src/shared/services"
import { CREDENTIAL_COMMANDS } from "../../packages/shared/src/agent-protocol/channels"
import { AGENT_RELEASE_PUBLIC_KEY } from "../../packages/shared/src/releases"

const ROOT = path.resolve(import.meta.dir, "../..")

function source(file: string): string {
  return readFileSync(path.join(ROOT, file), "utf8")
}

// The Electron app keeps its own copies until it leaves the repository.
describe("the Electron app's copies of the contract", () => {
  it("hold the release key the contract names", () => {
    expect(
      source("apps/desktop/src/main/agent-release.ts").includes(
        `"${AGENT_RELEASE_PUBLIC_KEY}"`
      )
    ).toBe(true)
  })

  it("keep the same credential commands", () => {
    expect([...ELECTRON_CREDENTIAL_COMMANDS]).toEqual([...CREDENTIAL_COMMANDS])
  })
})
