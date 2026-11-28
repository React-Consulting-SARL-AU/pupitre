import { copyFileSync, mkdirSync, readdirSync, rmSync } from "node:fs"
import path from "node:path"
import { artefactOf } from "../../packages/shared/src/releases/artefacts"
import { hasFlag, releasePublicKey, say, variable } from "./cli"
import { run } from "./shell"

// One system per host: notarization and Trusted Signing cannot cross-build.
const ROOT = path.resolve(import.meta.dir, "../..")

const DESKTOP_DIR = path.join(ROOT, "apps/desktop-rs")

const PACKAGE_DIR = path.join(DESKTOP_DIR, "target/package")

// The release workflow hands this folder to the publish job as a run artifact.
export const STAGE_DIR = path.join(DESKTOP_DIR, "target/stage")

const SYSTEMS = {
  darwin: "macos",
  linux: "linux",
  win32: "windows",
} as const

export type System = (typeof SYSTEMS)[keyof typeof SYSTEMS]

export function systemOfHost(platform: string): System {
  const system = SYSTEMS[platform as keyof typeof SYSTEMS]

  if (!system) {
    throw new Error(`${platform} is not a system the app ships on.`)
  }

  return system
}

export function publishable(
  system: System,
  files: readonly string[]
): string[] {
  return files.filter((file) => artefactOf(file)?.os === system).sort()
}

const STABLE_CHANNEL = "stable"

const MAC_SIGNING = [
  "APPLE_API_KEY_CONTENT",
  "APPLE_API_KEY_ID",
  "APPLE_API_ISSUER",
  "APPLE_CERTIFICATE",
  "APPLE_CERTIFICATE_PASSWORD",
] as const

const WINDOWS_SIGNING = [
  "AZURE_SIGNING_ENDPOINT",
  "AZURE_SIGNING_ACCOUNT",
  "AZURE_SIGNING_PROFILE",
  "AZURE_TENANT_ID",
  "AZURE_CLIENT_ID",
  "AZURE_CLIENT_SECRET",
] as const

// Installed apps update from stable, so stable ships signed or not at all.
export function signingRequired(channel: string): boolean {
  return channel === STABLE_CHANNEL
}

// Stopgap until Azure Trusted Signing exists.
export function windowsSigningRequired(
  channel: string,
  env: NodeJS.ProcessEnv
): boolean {
  return signingRequired(channel) && env.PUPITRE_ALLOW_UNSIGNED_WINDOWS !== "1"
}

// The packaging scripts sign only when handed the names: a stable build must stop before, not ship unsigned.
export function missingSigning(
  system: System,
  channel: string,
  env: NodeJS.ProcessEnv
): string[] {
  const names = {
    linux: [],
    macos: signingRequired(channel) ? MAC_SIGNING : [],
    windows: windowsSigningRequired(channel, env) ? WINDOWS_SIGNING : [],
  }[system]

  return names.filter((name) => !env[name])
}

const PACKAGERS: Record<System, string[]> = {
  linux: ["bash", "packaging/linux/package.sh"],
  macos: ["bash", "packaging/macos/package.sh"],
  windows: ["pwsh", "-NoProfile", "-File", "packaging/windows/package.ps1"],
}

// What the app is built with: where it updates from, on which channel, and the key it trusts.
export function buildSettings(env: NodeJS.ProcessEnv): NodeJS.ProcessEnv {
  return {
    PUPITRE_DOWNLOADS_URL: variable(env, "downloadsUrl"),
    PUPITRE_PACKAGE_DIR: PACKAGE_DIR,
    PUPITRE_RELEASE_PUBLIC_KEY: releasePublicKey(env),
    PUPITRE_RELEASE_VERSION: variable(env, "version"),
    PUPITRE_UPDATE_CHANNEL: variable(env, "channel"),
  }
}

function build(system: System, env: NodeJS.ProcessEnv, dryRun: boolean): void {
  const channel = variable(env, "channel")
  const missing = missingSigning(system, channel, env)

  if (missing.length > 0) {
    throw new Error(
      `the ${channel} channel ships a signed ${system} app: ${missing.join(", ")} not set.`
    )
  }

  if (system === "windows" && !windowsSigningRequired(channel, env)) {
    say(
      "PUPITRE_ALLOW_UNSIGNED_WINDOWS is set: this Windows build may ship without Authenticode."
    )
  }

  rmSync(PACKAGE_DIR, { force: true, recursive: true })
  run(PACKAGERS[system], {
    cwd: DESKTOP_DIR,
    dryRun,
    env: buildSettings(env),
  })
}

function stage(system: System, dryRun: boolean): void {
  const files = publishable(system, dryRun ? [] : readdirSync(PACKAGE_DIR))

  if (files.length === 0 && !dryRun) {
    throw new Error(
      `${PACKAGE_DIR} holds nothing publishable: the build produced no installer.`
    )
  }

  mkdirSync(STAGE_DIR, { recursive: true })

  for (const file of files) {
    copyFileSync(path.join(PACKAGE_DIR, file), path.join(STAGE_DIR, file))
  }

  say(`${system}: ${files.length} files staged in ${STAGE_DIR}`)
}

export function desktopCommand(
  argv: readonly string[],
  env: NodeJS.ProcessEnv = process.env
): void {
  const dryRun = hasFlag(argv, "dry-run")
  const system = systemOfHost(process.platform)

  build(system, env, dryRun)
  stage(system, dryRun)
}
