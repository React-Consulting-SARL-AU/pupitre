import { readFileSync, writeFileSync } from "node:fs"
import path from "node:path"
import { APP_MANIFEST, appVersion, WORKSPACE_VERSION_RE } from "./check"
import { argumentOf, say } from "./cli"
import {
  bump,
  compareRelease,
  isReleaseVersion,
  lastVersion,
  originTags,
  pendingVersion,
} from "./resolve"
import { run } from "./shell"

const ROOT = path.resolve(import.meta.dir, "../..")

const MANIFEST = path.join(ROOT, APP_MANIFEST)

export function partOf(argv: readonly string[]): "major" | "minor" | "patch" {
  if (argv.includes("--major")) {
    return "major"
  }

  if (argv.includes("--minor")) {
    return "minor"
  }

  return "patch"
}

function named(requested: string, last: string | null): string {
  if (!isReleaseVersion(requested)) {
    throw new Error(`--version=${requested} is not a version: X.Y.Z, no v.`)
  }

  if (last && compareRelease(requested, last) <= 0) {
    throw new Error(`--version=${requested} must be above ${last}.`)
  }

  return requested
}

function partNamed(argv: readonly string[]): boolean {
  return argv.includes("--major") || argv.includes("--minor")
}

export function nextVersion(
  argv: readonly string[],
  last: string | null,
  declared: string,
  pending: string | null = null
): string {
  const requested = argumentOf(argv, "version")

  if (requested) {
    return named(requested, last)
  }

  if (pending) {
    return pending
  }

  if (!last) {
    return declared
  }

  // A manifest already above the last tag is the first pass's work, which the second pass resumes.
  if (
    !partNamed(argv) &&
    isReleaseVersion(declared) &&
    compareRelease(declared, last) > 0
  ) {
    return declared
  }

  return bump(last, partOf(argv))
}

// Rewritten in place so the manifest keeps its formatting and key order.
export function writeAppVersion(version: string, manifest = MANIFEST): void {
  const source = readFileSync(manifest, "utf8")

  if (!WORKSPACE_VERSION_RE.test(source)) {
    throw new Error(`${manifest} has no "version" line.`)
  }

  writeFileSync(
    manifest,
    source.replace(WORKSPACE_VERSION_RE, `$1${version}$3`)
  )
}

// The lockfile names each crate of the workspace with its version: `--locked` builds refuse a stale one.
function lockAppVersion(): void {
  run([
    "cargo",
    "update",
    "--workspace",
    "--offline",
    "--manifest-path",
    MANIFEST,
  ])
}

export function nextCommand(argv: readonly string[]): void {
  const held = originTags()
  const last = lastVersion(held)
  const pending = pendingVersion(held)
  const version = nextVersion(argv, last, appVersion(), pending)

  writeAppVersion(version)
  lockAppVersion()
  say(
    pending
      ? `v${pending} is tagged here and not on origin: resuming it (${APP_MANIFEST})`
      : `${last ?? "no tag yet"} -> ${version} (${APP_MANIFEST})`
  )
}
