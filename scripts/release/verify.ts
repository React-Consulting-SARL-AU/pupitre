import { createPublicKey, verify } from "node:crypto"
import {
  APP_UPDATE_MANIFEST,
  type AppUpdateManifest,
  AppUpdateManifestSchema,
  DESKTOP_SYSTEMS,
  signedAppMessage,
} from "../../packages/shared/src/releases"
import { channelKey } from "../../packages/shared/src/releases/artefacts"
import { releasePublicKey, say, variable } from "./cli"

export interface Build {
  os: string
  arch: string
  format: string
  url: string
  bytes: number
}

interface Release {
  version: string
  channel: string
  builds: Build[]
}

const ED25519_SPKI_PREFIX = "302a300506032b6570032100"

export function verdictOf(
  status: number,
  contentLength: string | null,
  bytes: number
): string | null {
  if (status !== 200) {
    return `answers ${status}`
  }

  if (Number(contentLength) !== bytes) {
    return `is ${contentLength} bytes, not ${bytes}`
  }

  return null
}

// What an installed app would refuse in this feed, before it downloads anything.
export function manifestFailures(
  manifest: AppUpdateManifest,
  version: string,
  publicKey: string
): string[] {
  const key = createPublicKey({
    format: "der",
    key: Buffer.concat([
      Buffer.from(ED25519_SPKI_PREFIX, "hex"),
      Buffer.from(publicKey, "base64"),
    ]),
    type: "spki",
  })
  const failures: string[] = []

  if (manifest.version !== version) {
    failures.push(`it names ${manifest.version}, not ${version}`)
  }

  for (const system of DESKTOP_SYSTEMS) {
    if (!manifest.builds.some((build) => build.os === system)) {
      failures.push(`it offers no update to ${system}`)
    }
  }

  for (const build of manifest.builds) {
    const message = Buffer.from(
      signedAppMessage(manifest.version, build.os, build.arch, build.sha256)
    )

    if (!verify(null, message, key, Buffer.from(build.signature, "base64"))) {
      failures.push(
        `the release key does not vouch for ${build.os}/${build.arch}`
      )
    }
  }

  return failures
}

export async function describedRelease(
  platform: string,
  version: string
): Promise<Release> {
  const response = await fetch(
    new URL(`/api/v1/releases/app/${version}`, platform)
  )

  if (!response.ok) {
    throw new Error(
      `${platform} does not describe ${version}: ${response.status}`
    )
  }

  return ((await response.json()) as { data: Release }).data
}

async function servedWhole(url: string, bytes: number): Promise<string | null> {
  const response = await fetch(url, { method: "HEAD" })

  return verdictOf(
    response.status,
    response.headers.get("content-length"),
    bytes
  )
}

async function feedFailures(
  url: string,
  version: string,
  publicKey: string
): Promise<string[]> {
  const response = await fetch(url)

  if (!response.ok) {
    return [`${url} answers ${response.status}`]
  }

  const parsed = AppUpdateManifestSchema.safeParse(await response.json())

  if (!parsed.success) {
    return [`${url} is no feed an app reads: ${parsed.error.message}`]
  }

  const failures = manifestFailures(parsed.data, version, publicKey).map(
    (failure) => `${url}: ${failure}`
  )

  for (const build of parsed.data.builds) {
    const verdict = await servedWhole(build.url, build.bytes)
    const signature = await fetch(`${build.url}.sig`, { method: "HEAD" })

    say(
      `  - ${build.url}: ${verdict ?? "whole"}, signature ${signature.status}`
    )

    if (verdict) {
      failures.push(`${build.url}, named by ${url}, ${verdict}`)
    }

    if (!signature.ok) {
      failures.push(`${build.url}.sig answers ${signature.status}`)
    }
  }

  return failures
}

export async function verifyRelease(env: NodeJS.ProcessEnv): Promise<string[]> {
  const version = variable(env, "version")
  const channel = variable(env, "channel")
  const platform = variable(env, "platform")
  const downloads = variable(env, "downloadsUrl")
  const release = await describedRelease(platform, version)
  const failures: string[] = []

  say(
    `${platform}: ${version} in ${release.channel}, ${release.builds.length} builds`
  )

  for (const build of release.builds) {
    const verdict = await servedWhole(build.url, build.bytes)

    say(`- ${build.os}/${build.arch} ${build.format}: ${build.url}`)

    if (verdict) {
      failures.push(`${build.url} ${verdict}`)
    }
  }

  const feed = `${downloads}/${channelKey(channel, APP_UPDATE_MANIFEST)}`

  say(`- feed ${feed}`)
  failures.push(...(await feedFailures(feed, version, releasePublicKey(env))))

  return failures
}

export async function verifyCommand(
  env: NodeJS.ProcessEnv = process.env
): Promise<void> {
  const failures = await verifyRelease(env)

  if (failures.length > 0) {
    throw new Error(
      `the release is not downloadable:\n${failures.map((line) => `- ${line}`).join("\n")}`
    )
  }
}
