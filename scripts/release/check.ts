import { readFileSync } from "node:fs"
import path from "node:path"
import { checkEntries, locales } from "../release-notes"
import { say, variable } from "./cli"

const ROOT = path.resolve(import.meta.dir, "../..")

// Every crate of the app reads its workspace's version as CARGO_PKG_VERSION, the one hello sends.
export const APP_MANIFEST = "apps/desktop-rs/Cargo.toml"

export const APP_LOCKFILE = "apps/desktop-rs/Cargo.lock"

// The first line-leading `version` is `[workspace.package]`'s; dependencies carry theirs inline.
export const WORKSPACE_VERSION_RE = /^(version\s*=\s*")([^"]*)(")/m

export function appVersion(root = ROOT): string {
  const manifest = readFileSync(path.join(root, APP_MANIFEST), "utf8")

  return manifest.match(WORKSPACE_VERSION_RE)?.[2] ?? ""
}

export function checkRelease(version: string, root = ROOT): string[] {
  const failures = checkEntries(version)
  const declared = appVersion(root)

  if (declared !== version) {
    failures.push(
      `${APP_MANIFEST} declares ${declared || "nothing"}, the tag says ${version}`
    )
  }

  return failures
}

export function checkCommand(env: NodeJS.ProcessEnv = process.env): void {
  const version = variable(env, "version")
  const failures = checkRelease(version)

  if (failures.length > 0) {
    throw new Error(
      `${version} cannot be released:\n${failures.map((line) => `- ${line}`).join("\n")}`
    )
  }

  say(`${version}: changelog in ${locales().join(", ")}, app version matches.`)
}
