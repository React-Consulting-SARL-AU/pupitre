import { describe, expect, it } from "bun:test"
import { createPublicKey, verify } from "node:crypto"
import {
  AGENT_RELEASE_PUBLIC_KEY,
  type AppUpdateManifest,
  AppUpdateManifestSchema,
  signedAppMessage,
} from "./index"
import fixtures from "./manifest.fixtures.json"

const ED25519_SPKI_PREFIX = "302a300506032b6570032100"

function holds(manifest: AppUpdateManifest, publicKey: string): boolean {
  const key = createPublicKey({
    format: "der",
    key: Buffer.concat([
      Buffer.from(ED25519_SPKI_PREFIX, "hex"),
      Buffer.from(publicKey, "base64"),
    ]),
    type: "spki",
  })

  return manifest.builds.every((build) =>
    verify(
      null,
      Buffer.from(
        signedAppMessage(manifest.version, build.os, build.arch, build.sha256)
      ),
      key,
      Buffer.from(build.signature, "base64")
    )
  )
}

describe("the release key", () => {
  it("is a raw 32-byte Ed25519 public key", () => {
    expect(Buffer.from(AGENT_RELEASE_PUBLIC_KEY, "base64")).toHaveLength(32)
  })
})

describe("the message an app artefact is signed over", () => {
  it("binds version, system, chip and digest under the app's own preamble", () => {
    expect(signedAppMessage("3.0.0", "macos", "universal", "ab")).toBe(
      "pupitre-app\n3.0.0\nmacos\nuniversal\nab\n"
    )
  })
})

describe("release.json, the feed an installed app reads", () => {
  it("accepts one build per system and chip, each vouched for by the key", () => {
    for (const { name, manifest } of fixtures.valid) {
      const parsed = AppUpdateManifestSchema.safeParse(manifest)

      expect([name, parsed.success]).toEqual([name, true])
      expect(holds(parsed.data as AppUpdateManifest, fixtures.public_key)).toBe(
        true
      )
    }
  })

  it("reads a forged build as a feed, which the key then refuses", () => {
    for (const { name, manifest } of fixtures.forged) {
      const parsed = AppUpdateManifestSchema.safeParse(manifest)

      expect([name, parsed.success]).toEqual([name, true])
      expect([
        name,
        holds(parsed.data as AppUpdateManifest, fixtures.public_key),
      ]).toEqual([name, false])
    }
  })

  it("refuses a feed the updater could misread", () => {
    for (const { name, manifest } of fixtures.invalid) {
      expect([
        name,
        AppUpdateManifestSchema.safeParse(manifest).success,
      ]).toEqual([name, false])
    }
  })
})
