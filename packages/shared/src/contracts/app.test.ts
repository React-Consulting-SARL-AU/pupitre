import { describe, expect, it } from "bun:test"
import { requiresPrivilege } from "../agent-protocol"
import { COMMAND_TIMEOUTS_MS } from "../agent-protocol/timeouts"
import { KEY_APPROVAL_HEADER, KEY_APPROVAL_NAMESPACE } from "../keys"
import { PUPITRE_ORIGINS } from "../legal"
import { FREE_SERVERS } from "../plans"
import { AGENT_RELEASE_PUBLIC_KEY } from "../releases"
import { buildAppContract, renderAppContract } from "./app"

describe("the app contract", () => {
  const contract = buildAppContract()
  const constant = (name: string) =>
    contract.$defs[name]?.const as Record<string, unknown>

  it("types the update feed and carries the tables the app read from TypeScript", () => {
    expect(Object.keys(contract.$defs)).toEqual([
      "AppUpdateManifest",
      "AppUpdateBuild",
      "CommandTimeouts",
      "PrivilegeEscalations",
      "Channels",
      "ConnectionKinds",
      "KeyApprovals",
      "Platform",
      "Releases",
    ])
  })

  it("requires version, notes and builds, each build by reference", () => {
    const manifest = contract.$defs.AppUpdateManifest as {
      required: string[]
      properties: { builds: { items: { $ref: string } } }
    }

    expect(manifest.required).toEqual(["version", "notes", "builds"])
    expect(manifest.properties.builds.items.$ref).toBe("#/$defs/AppUpdateBuild")
  })

  it("carries the values as TypeScript holds them", () => {
    expect(constant("CommandTimeouts").commands).toEqual(COMMAND_TIMEOUTS_MS)
    expect(constant("Platform").free_servers).toBe(FREE_SERVERS)
    expect(constant("Releases").public_key).toBe(AGENT_RELEASE_PUBLIC_KEY)
    expect(constant("KeyApprovals")).toEqual({
      namespace: KEY_APPROVAL_NAMESPACE,
      header: KEY_APPROVAL_HEADER,
    })
    expect((constant("Platform").origins as Record<string, string>).site).toBe(
      PUPITRE_ORIGINS.site
    )
  })

  it("describes privilege escalations as requiresPrivilege applies them", () => {
    expect(constant("PrivilegeEscalations")).toEqual({
      "project.add": { unprotects: [] },
      "project.update": { unprotects: ["patch"] },
      "agent.upgrade": { flag: ["allow_downgrade"] },
    })
    expect(requiresPrivilege("project.add", { protected: false })).toBe(true)
    expect(
      requiresPrivilege("project.update", { patch: { protected: false } })
    ).toBe(true)
    expect(requiresPrivilege("agent.upgrade", { allow_downgrade: true })).toBe(
      true
    )
    expect(requiresPrivilege("agent.upgrade", {})).toBe(false)
  })

  it("renders as stable JSON", () => {
    expect(renderAppContract()).toBe(renderAppContract())
    expect(renderAppContract().endsWith("}\n")).toBe(true)
  })
})
