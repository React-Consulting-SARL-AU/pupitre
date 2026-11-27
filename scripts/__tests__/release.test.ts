import { describe, expect, it } from "bun:test"
import { execFileSync } from "node:child_process"
import { createPublicKey, generateKeyPairSync, verify } from "node:crypto"
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import path from "node:path"
import { compatibility } from "../../packages/shared/src/compat"
import {
  AGENT_RELEASE_PUBLIC_KEY,
  signedAppMessage,
} from "../../packages/shared/src/releases"
import { artefactOf } from "../../packages/shared/src/releases/artefacts"
import { helloFrom, refuseForeignKey } from "../release/agent"
import {
  releaseKey,
  requireEverySystem,
  signArtefact,
  updateManifest,
} from "../release/app"
import { appVersion } from "../release/check"
import {
  argumentOf,
  hasFlag,
  releasePublicKey,
  required,
  variable,
} from "../release/cli"
import {
  buildSettings,
  missingSigning,
  publishable,
  signingRequired,
  systemOfHost,
  windowsSigningRequired,
} from "../release/desktop"
import { githubReleaseNotes } from "../release/github-release"
import { ciVerdict, pullRequestTitle } from "../release/merge"
import { nextVersion, partOf, writeAppVersion } from "../release/next"
import { FEEDS, partOf as promotedPart } from "../release/promote"
import { keys } from "../release/r2"
import {
  bump,
  formatRelease,
  lastVersion,
  onReleaseBranch,
  originTags,
  pendingVersion,
  versionOfTag,
} from "../release/resolve"
import { parseTemplate } from "../release/secrets"
import { tagPlan } from "../release/ship"
import { manifestFailures, verdictOf } from "../release/verify"

describe("the command line of a step", () => {
  it("reads a flag's value, a bare flag, and refuses an empty variable", () => {
    const argv = ["build", "--version=1.2.3", "--dry-run"]

    expect(argumentOf(argv, "version")).toBe("1.2.3")
    expect(argumentOf(argv, "channel")).toBeUndefined()
    expect(hasFlag(argv, "dry-run")).toBe(true)
    expect(() => required("X", "")).toThrow("X is not set")
    expect(variable({ PUPITRE_RELEASE_VERSION: "1.2.3" }, "version")).toBe(
      "1.2.3"
    )
    expect(() => variable({}, "version")).toThrow("PUPITRE_RELEASE_VERSION")
  })
})

describe("what a tag and a branch say", () => {
  it("reads a version out of a v tag and nothing else", () => {
    expect(versionOfTag("v0.1.0")).toBe("0.1.0")
    expect(versionOfTag("v10.2.33")).toBe("10.2.33")
    expect(versionOfTag("0.1.0")).toBeNull()
    expect(versionOfTag("v0.1")).toBeNull()
    expect(versionOfTag("v0.1.0-rc1")).toBeNull()
  })

  it("writes the resolution as the lines a runner appends to its environment", () => {
    const release = { channel: "stable", version: "0.1.0" }

    expect(formatRelease(release, "env").split("\n")).toEqual([
      "PUPITRE_RELEASE_VERSION=0.1.0",
      "PUPITRE_RELEASE_CHANNEL=stable",
    ])
    expect(JSON.parse(formatRelease(release, "json"))).toEqual(release)
  })

  it("names the pull request after the tag", () => {
    expect(pullRequestTitle("0.2.0")).toBe("release: v0.2.0")
  })
})

describe("the checks a release merge waits for", () => {
  const run = (
    id: number,
    name: string,
    status: string,
    conclusion: string | null = null
  ) => ({ conclusion, id, name, status })

  it("passes once the CI job called by the release succeeded", () => {
    expect(ciVerdict([run(1, "CI / Quality", "completed", "success")])).toEqual(
      { state: "passed" }
    )
  })

  it("counts the CI job of a pull request run as well", () => {
    expect(ciVerdict([run(1, "Quality", "completed", "success")])).toEqual({
      state: "passed",
    })
  })

  it("reports no check when the CI job never ran on the commit", () => {
    expect(ciVerdict([])).toEqual({ state: "missing" })
    expect(
      ciVerdict([
        run(1, "Agent", "completed", "success"),
        run(2, "Merge into main", "in_progress"),
      ])
    ).toEqual({ state: "missing" })
  })

  it("waits while the CI job is queued or running", () => {
    expect(ciVerdict([run(1, "CI / Quality", "in_progress")])).toEqual({
      state: "pending",
    })
  })

  it("fails on any conclusion other than success", () => {
    for (const conclusion of [
      "failure",
      "cancelled",
      "timed_out",
      "action_required",
      "skipped",
      "neutral",
    ]) {
      expect(
        ciVerdict([run(1, "CI / Quality", "completed", conclusion)])
      ).toEqual({
        reason: `CI / Quality: ${conclusion}`,
        state: "failed",
      })
    }
  })

  it("judges each CI job by its latest attempt", () => {
    expect(
      ciVerdict([
        run(1, "CI / Quality", "completed", "failure"),
        run(2, "CI / Quality", "completed", "success"),
      ])
    ).toEqual({ state: "passed" })
    expect(
      ciVerdict([
        run(2, "CI / Quality", "completed", "failure"),
        run(1, "CI / Quality", "completed", "success"),
      ])
    ).toEqual({ reason: "CI / Quality: failure", state: "failed" })
  })

  it("fails when one CI job failed even if another passed", () => {
    expect(
      ciVerdict([
        run(1, "CI / Quality", "completed", "success"),
        run(2, "Quality", "completed", "failure"),
      ])
    ).toEqual({ reason: "Quality: failure", state: "failed" })
  })
})

describe("the branch a release leaves from", () => {
  it("is staging, named by HEAD or holding the commit a runner checked out", () => {
    expect(onReleaseBranch("staging", () => false)).toBe(true)
    expect(onReleaseBranch("HEAD", () => true)).toBe(true)
    expect(onReleaseBranch("HEAD", () => false)).toBe(false)
    expect(onReleaseBranch("main", () => true)).toBe(false)
    expect(onReleaseBranch("feature", () => true)).toBe(false)
  })
})

describe("the template of the release environment", () => {
  it("tells a 1Password reference from a plain value, and skips comments", () => {
    const source = [
      "# what a release needs",
      "",
      "PUPITRE_DOWNLOADS_URL=https://dl.example",
      'R2_SECRET_ACCESS_KEY="op://Vault/note/R2_SECRET_ACCESS_KEY"',
      "PUPITRE_PUBLISH_TOKEN=op://Vault/note/PUPITRE_PUBLISH_TOKEN",
    ].join("\n")

    expect(parseTemplate(source)).toEqual([
      {
        name: "PUPITRE_DOWNLOADS_URL",
        secret: false,
        value: "https://dl.example",
      },
      {
        name: "R2_SECRET_ACCESS_KEY",
        secret: true,
        value: "op://Vault/note/R2_SECRET_ACCESS_KEY",
      },
      {
        name: "PUPITRE_PUBLISH_TOKEN",
        secret: true,
        value: "op://Vault/note/PUPITRE_PUBLISH_TOKEN",
      },
    ])
  })
})

function throwawayKey(): { raw: string; publicKey: string } {
  const pair = generateKeyPairSync("ed25519")
  const seed = pair.privateKey
    .export({ format: "der", type: "pkcs8" })
    .subarray(-32)
  const publicRaw = pair.publicKey
    .export({ format: "der", type: "spki" })
    .subarray(-32)

  return {
    publicKey: publicRaw.toString("base64"),
    raw: Buffer.concat([seed, publicRaw]).toString("base64"),
  }
}

const UPDATES = [
  "Pupitre-3.0.0-universal.app.tar.gz",
  "Pupitre-3.0.0-x64.exe",
  "Pupitre-3.0.0-x64.AppImage",
]

function signedUpdates(raw: string, version = "3.0.0") {
  const key = releaseKey(raw)

  return [...UPDATES, "Pupitre-3.0.0-universal.dmg", "Pupitre-3.0.0-amd64.deb"]
    .map(artefactOf)
    .filter((artefact) => artefact !== null)
    .map((artefact) => {
      const sha256 = "ab".repeat(32)

      return {
        artefact,
        bytes: 1000,
        sha256,
        signature: signArtefact(
          key,
          version,
          artefact.os,
          artefact.arch,
          sha256
        ),
      }
    })
}

describe("what a customer can download once a version is published", () => {
  it("writes the feed from the update archives alone, with the address each is downloaded at", () => {
    const { raw } = throwawayKey()
    const manifest = updateManifest(
      "3.0.0",
      "Notes",
      "https://dl.example/",
      signedUpdates(raw)
    )

    expect(manifest.builds.map((build) => build.url)).toEqual(
      UPDATES.map((file) => `https://dl.example/app/3.0.0/${file}`)
    )
    expect(manifest.builds.map((build) => build.format)).toEqual([
      "tar.gz",
      "exe",
      "AppImage",
    ])
  })

  it("passes a feed the key vouches for, and names what an app would refuse", () => {
    const { raw, publicKey } = throwawayKey()
    const manifest = updateManifest(
      "3.0.0",
      "Notes",
      "https://dl.example",
      signedUpdates(raw)
    )

    expect(manifestFailures(manifest, "3.0.0", publicKey)).toEqual([])
    expect(manifestFailures(manifest, "3.0.1", publicKey)).toEqual([
      "it names 3.0.0, not 3.0.1",
    ])
    expect(
      manifestFailures(manifest, "3.0.0", throwawayKey().publicKey)
    ).toHaveLength(3)
    expect(
      manifestFailures(
        { ...manifest, builds: manifest.builds.slice(1) },
        "3.0.0",
        publicKey
      )
    ).toEqual(["it offers no update to macos"])
  })

  it("trusts the key the apps carry unless a dry run names another", () => {
    expect(releasePublicKey({})).toBe(AGENT_RELEASE_PUBLIC_KEY)
    expect(releasePublicKey({ PUPITRE_RELEASE_PUBLIC_KEY: "other" })).toBe(
      "other"
    )
  })

  it("accepts a file the bucket serves whole, and names what is missing or short", () => {
    expect(verdictOf(200, "1234", 1234)).toBeNull()
    expect(verdictOf(404, null, 1234)).toBe("answers 404")
    expect(verdictOf(200, "12", 1234)).toBe("is 12 bytes, not 1234")
  })
})

describe("the GitHub release of a version", () => {
  const builds = [
    {
      os: "linux",
      arch: "x64",
      format: "deb",
      url: "https://dl.example/app/2.0.0/pupitre_2.0.0_amd64.deb",
      bytes: 102_036_640,
    },
    {
      os: "macos",
      arch: "arm64",
      format: "dmg",
      url: "https://dl.example/app/2.0.0/Pupitre-2.0.0-arm64.dmg",
      bytes: 131_803_555,
    },
    {
      os: "windows",
      arch: "x64",
      format: "exe",
      url: "https://dl.example/app/2.0.0/Pupitre-Setup-2.0.0-x64.exe",
      bytes: 119_199_700,
    },
  ]

  it("opens on the release notes, then links every download from the bucket, macOS first", () => {
    const notes = githubReleaseNotes("## The app\n\n- A change.\n", builds)
    const rows = notes
      .split("\n")
      .filter((line) => line.startsWith("| ") && line.includes("]("))

    expect(notes.startsWith("## The app\n\n- A change.\n\n## Downloads")).toBe(
      true
    )
    expect(rows).toEqual([
      "| macOS | arm64 | [Pupitre-2.0.0-arm64.dmg](https://dl.example/app/2.0.0/Pupitre-2.0.0-arm64.dmg) | 125.7 MB |",
      "| Windows | x64 | [Pupitre-Setup-2.0.0-x64.exe](https://dl.example/app/2.0.0/Pupitre-Setup-2.0.0-x64.exe) | 113.7 MB |",
      "| Linux | x64 | [pupitre_2.0.0_amd64.deb](https://dl.example/app/2.0.0/pupitre_2.0.0_amd64.deb) | 97.3 MB |",
    ])
  })

  it("says why the agent is not attached and where every version lives", () => {
    const notes = githubReleaseNotes("Notes", builds)

    expect(notes).toContain("The agent is not attached")
    expect(notes).toContain("https://pupitre.studio/download/")
  })
})

describe("the next version", () => {
  it("follows the last tag by the part asked, or takes the version given", () => {
    expect(bump("0.1.0", "patch")).toBe("0.1.1")
    expect(bump("0.1.9", "minor")).toBe("0.2.0")
    expect(bump("1.4.2", "major")).toBe("2.0.0")
    expect(() => bump("v1", "patch")).toThrow("semver")
    expect(partOf(["--minor"])).toBe("minor")
    expect(partOf([])).toBe("patch")
    expect(nextVersion(["--minor"], "0.1.0", "0.0.0")).toBe("0.2.0")
    expect(nextVersion([], null, "0.1.0")).toBe("0.1.0")
    expect(nextVersion(["--version=3.0.0"], "0.1.0", "0.0.0")).toBe("3.0.0")
  })

  it("keeps the version the first pass wrote when the second pass names no part", () => {
    expect(nextVersion([], "0.9.1", "1.0.0")).toBe("1.0.0")
    expect(nextVersion(["--major"], "0.9.1", "1.0.0")).toBe("1.0.0")
    expect(nextVersion([], "0.9.1", "0.10.0")).toBe("0.10.0")
    expect(nextVersion(["--minor"], "0.9.1", "0.9.2")).toBe("0.10.0")
    expect(nextVersion([], "0.9.1", "0.9.1")).toBe("0.9.2")
    expect(nextVersion(["--major"], "0.9.1", "0.9.1")).toBe("1.0.0")
  })

  it("refuses a named version that is no version, or not above the last tag", () => {
    expect(() => nextVersion(["--version=v1.0.0"], "0.9.1", "0.9.1")).toThrow(
      "not a version"
    )
    expect(() => nextVersion(["--version=01.0.0"], "0.9.1", "0.9.1")).toThrow(
      "not a version"
    )
    expect(() => nextVersion(["--version=0.9.1"], "0.9.1", "0.9.1")).toThrow(
      "above 0.9.1"
    )
    expect(() => nextVersion(["--version=0.10.0"], "1.0.0", "1.0.0")).toThrow(
      "above 1.0.0"
    )
    expect(nextVersion(["--version=0.10.0"], "0.9.1", "0.9.1")).toBe("0.10.0")
  })

  it("keeps a version tagged here and not on origin, unless one is named", () => {
    expect(nextVersion([], "0.1.0", "0.1.1", "0.1.1")).toBe("0.1.1")
    expect(nextVersion(["--minor"], "0.1.0", "0.1.1", "0.1.1")).toBe("0.1.1")
    expect(nextVersion(["--version=3.0.0"], "0.1.0", "0.1.1", "0.1.1")).toBe(
      "3.0.0"
    )
  })

  it("rewrites the workspace's version line and no dependency's", () => {
    const dir = mkdtempSync(path.join(tmpdir(), "pupitre-next-"))
    const manifest = path.join(dir, "Cargo.toml")
    const workspace = (version: string) =>
      `[workspace]\nmembers = ["crates/*"]\n\n[workspace.package]\nversion = "${version}"\nedition = "2024"\n\n[workspace.dependencies]\ngpui-base = { version = "=0.11.0" }\n`

    writeFileSync(manifest, workspace("2.7.0"))
    writeAppVersion("3.0.0", manifest)

    expect(readFileSync(manifest, "utf8")).toBe(workspace("3.0.0"))
  })
})

describe("the tags a release counts", () => {
  // A hook exports GIT_DIR: inherited, it points these throwaway repositories' commands at the real one.
  for (const key of Object.keys(process.env)) {
    if (key.startsWith("GIT_")) {
      delete process.env[key]
    }
  }

  // Bun hands a child the environment it started with unless `env` is given: deleting the keys is not enough.
  const env = { ...process.env }
  const dir = mkdtempSync(path.join(tmpdir(), "pupitre-tags-"))
  const origin = path.join(dir, "origin.git")
  const work = path.join(dir, "work")
  const git = (...argv: string[]): string =>
    execFileSync(
      "git",
      ["-c", "user.name=t", "-c", "user.email=t@t", ...argv],
      { cwd: work, encoding: "utf8", env }
    ).trim()
  const commit = (message: string): void => {
    writeFileSync(path.join(work, message), message)
    git("add", ".")
    git("commit", "-q", "-m", message)
  }

  execFileSync("git", ["init", "-q", "--bare", origin], { env })
  execFileSync("git", ["init", "-q", "-b", "staging", work], { env })
  git("remote", "add", "origin", origin)
  commit("one")

  it("counts no tag before the first release", () => {
    expect(originTags(work)).toEqual(new Set())
    expect(lastVersion(originTags(work), work)).toBeNull()
    expect(pendingVersion(originTags(work), work)).toBeNull()
  })

  it("counts a tag once origin holds it", () => {
    git("tag", "-a", "v0.1.0", "-m", "Pupitre 0.1.0")
    git("push", "-q", "origin", "staging", "v0.1.0")
    commit("two")

    expect(originTags(work)).toEqual(new Set(["v0.1.0"]))
    expect(lastVersion(originTags(work), work)).toBe("0.1.0")
    expect(pendingVersion(originTags(work), work)).toBeNull()
  })

  it("reads a tag on HEAD that origin lacks as a release to resume, not as one out", () => {
    git("tag", "-a", "v0.1.1", "-m", "Pupitre 0.1.1")

    expect(lastVersion(originTags(work), work)).toBe("0.1.0")
    expect(pendingVersion(originTags(work), work)).toBe("0.1.1")
    expect(nextVersion([], "0.1.0", "0.1.1", "0.1.1")).toBe("0.1.1")

    git("push", "-q", "origin", "staging", "v0.1.1")

    expect(lastVersion(originTags(work), work)).toBe("0.1.1")
    expect(pendingVersion(originTags(work), work)).toBeNull()
  })

  it("stops when origin cannot be asked", () => {
    git("remote", "set-url", "origin", path.join(dir, "nowhere.git"))

    expect(() => originTags(work)).toThrow("origin is out of reach")
  })
})

describe("what ship does with a tag", () => {
  it("cuts it, or only pushes one already on HEAD, and refuses one elsewhere", () => {
    expect(tagPlan("v0.1.1", null, "abc")).toBe("tag")
    expect(tagPlan("v0.1.1", "abc", "abc")).toBe("push")
    expect(() => tagPlan("v0.1.1", "def", "abc")).toThrow("another commit")
  })
})

describe("what must be true before a build", () => {
  it("reads the version the app declares", () => {
    const root = mkdtempSync(path.join(tmpdir(), "pupitre-release-"))

    mkdirSync(path.join(root, "apps/desktop-rs"), { recursive: true })
    writeFileSync(
      path.join(root, "apps/desktop-rs/Cargo.toml"),
      '[workspace]\nresolver = "3"\n\n[workspace.package]\nversion = "3.0.0"\n'
    )

    expect(appVersion(root)).toBe("3.0.0")
  })
})

describe("the agent's checks", () => {
  it("greets the agent as the app of the same release, which its floor accepts", () => {
    for (const version of ["1.0.0", "1.4.2", "2.0.0", "3.0.0"]) {
      const hello = JSON.parse(helloFrom(version))

      expect(hello.params.app_version).toBe(version)
      expect(compatibility(version, version)).toBe("ok")
    }
  })

  it("refuses to build with a private key whose public half no app trusts", () => {
    expect(() =>
      refuseForeignKey(AGENT_RELEASE_PUBLIC_KEY, AGENT_RELEASE_PUBLIC_KEY)
    ).not.toThrow()
    expect(() => refuseForeignKey("other", AGENT_RELEASE_PUBLIC_KEY)).toThrow(
      "nothing it signs would install"
    )
  })
})

describe("the app on a system", () => {
  it("names the system it runs on, and refuses one the app does not ship on", () => {
    expect(systemOfHost("darwin")).toBe("macos")
    expect(systemOfHost("win32")).toBe("windows")
    expect(systemOfHost("linux")).toBe("linux")
    expect(() => systemOfHost("freebsd")).toThrow("freebsd")
  })

  it("stages one system's installers and update archives, nothing else", () => {
    const files = [
      "Pupitre.app",
      "Pupitre-3.0.0-universal.dmg",
      "Pupitre-3.0.0-universal.app.tar.gz",
      "notarize.zip",
      "Pupitre-3.0.0-x64.exe",
      "Pupitre-3.0.0-x64.AppImage",
      "Pupitre-3.0.0-amd64.deb",
      "Pupitre.AppDir",
    ]

    expect(publishable("macos", files)).toEqual([
      "Pupitre-3.0.0-universal.app.tar.gz",
      "Pupitre-3.0.0-universal.dmg",
    ])
    expect(publishable("windows", files)).toEqual(["Pupitre-3.0.0-x64.exe"])
    expect(publishable("linux", files)).toEqual([
      "Pupitre-3.0.0-amd64.deb",
      "Pupitre-3.0.0-x64.AppImage",
    ])
  })

  it("builds the app for the channel, the bucket and the key the release names", () => {
    expect(
      buildSettings({
        PUPITRE_DOWNLOADS_URL: "https://dl.example",
        PUPITRE_RELEASE_CHANNEL: "stable",
        PUPITRE_RELEASE_VERSION: "3.0.0",
      })
    ).toMatchObject({
      PUPITRE_DOWNLOADS_URL: "https://dl.example",
      PUPITRE_RELEASE_PUBLIC_KEY: AGENT_RELEASE_PUBLIC_KEY,
      PUPITRE_RELEASE_VERSION: "3.0.0",
      PUPITRE_UPDATE_CHANNEL: "stable",
    })
  })

  it("refuses to build a stable macOS app without the certificate and the notarization key", () => {
    const complete = {
      APPLE_API_ISSUER: "issuer",
      APPLE_API_KEY_CONTENT: "cGVt",
      APPLE_API_KEY_ID: "KEYID12345",
      APPLE_CERTIFICATE: "cDEy",
      APPLE_CERTIFICATE_PASSWORD: "secret",
    }

    expect(missingSigning("macos", "stable", complete)).toEqual([])
    expect(
      missingSigning("macos", "stable", { ...complete, APPLE_CERTIFICATE: "" })
    ).toEqual(["APPLE_CERTIFICATE"])
    expect(missingSigning("macos", "beta", {})).toEqual([])
  })

  it("refuses to build a stable Windows app without the Trusted Signing names", () => {
    const complete = {
      AZURE_CLIENT_ID: "client",
      AZURE_CLIENT_SECRET: "secret",
      AZURE_SIGNING_ACCOUNT: "acct",
      AZURE_SIGNING_ENDPOINT: "https://weu.codesigning.azure.net",
      AZURE_SIGNING_PROFILE: "profile",
      AZURE_TENANT_ID: "tenant",
    }

    expect(missingSigning("windows", "stable", complete)).toEqual([])
    expect(missingSigning("windows", "stable", {})).toContain(
      "AZURE_SIGNING_ENDPOINT"
    )
    expect(
      missingSigning("windows", "stable", {
        PUPITRE_ALLOW_UNSIGNED_WINDOWS: "1",
      })
    ).toEqual([])
    expect(missingSigning("linux", "stable", {})).toEqual([])
  })

  it("holds the stable channel alone to a signed build", () => {
    expect(signingRequired("stable")).toBe(true)
    expect(signingRequired("beta")).toBe(false)
  })

  it("lets a stable Windows build go out unsigned only when the release says so", () => {
    expect(windowsSigningRequired("stable", {})).toBe(true)
    expect(
      windowsSigningRequired("stable", { PUPITRE_ALLOW_UNSIGNED_WINDOWS: "1" })
    ).toBe(false)
    expect(
      windowsSigningRequired("stable", {
        PUPITRE_ALLOW_UNSIGNED_WINDOWS: "true",
      })
    ).toBe(true)
    expect(windowsSigningRequired("beta", {})).toBe(false)
  })
})

describe("the release key over an installer", () => {
  it("signs what the app verifies, with the raw Ed25519 key the chain holds", () => {
    const key = releaseKey(throwawayKey().raw)
    const signature = signArtefact(
      key,
      "3.0.0",
      "macos",
      "universal",
      "ab".repeat(32)
    )
    const message = signedAppMessage(
      "3.0.0",
      "macos",
      "universal",
      "ab".repeat(32)
    )

    expect(
      verify(
        null,
        Buffer.from(message),
        createPublicKey(key),
        Buffer.from(signature, "base64")
      )
    ).toBe(true)
    expect(() => releaseKey("c2hvcnQ=")).toThrow("Ed25519")
  })
})

describe("where a version lives in the buckets", () => {
  it("keeps the agent and the app's declarations under the version", () => {
    expect(keys.agent("0.1.0", "release.json")).toBe("agent/0.1.0/release.json")
    expect(keys.appDeclarations("0.1.0")).toBe("app/0.1.0/publications.json")
  })
})

describe("the app handed over by the build jobs", () => {
  it("publishes only once every system left what its installed apps update from", () => {
    const staged = [
      "Pupitre-3.0.0-universal.dmg",
      "Pupitre-3.0.0-universal.app.tar.gz",
      "Pupitre-3.0.0-x64.exe",
      "Pupitre-3.0.0-x64.AppImage",
      "Pupitre-3.0.0-amd64.deb",
    ]

    expect(() => requireEverySystem(staged, "3.0.0")).not.toThrow()
    expect(() =>
      requireEverySystem(
        staged.filter((file) => !file.endsWith(".app.tar.gz")),
        "3.0.0"
      )
    ).toThrow("macos")
  })
})

describe("a rollback", () => {
  it("rolls back the agent, the app, or both", () => {
    expect(promotedPart([])).toBe("both")
    expect(promotedPart(["--only=agent"])).toBe("agent")
    expect(promotedPart(["--only=app"])).toBe("app")
    expect(() => promotedPart(["--only=site"])).toThrow("--only=site")
  })

  it("points each kind of installed app at its own feed", () => {
    expect(FEEDS).toEqual([
      "release.json",
      "latest.yml",
      "latest-mac.yml",
      "latest-linux.yml",
    ])
  })
})
