import { mkdtempSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import path from "node:path"
import { APP_UPDATE_MANIFEST } from "../../packages/shared/src/releases"
import {
  channelKey,
  objectKey,
} from "../../packages/shared/src/releases/artefacts"
import { argumentOf, hasFlag, say, variable } from "./cli"
import { platformFromEnv, promoteAgent, promoteApp } from "./platform"
import { type Bucket, bucket, get, has, put } from "./r2"

const LEADING_V_RE = /^v/

// What the Electron apps of 2.x read; they never read `release.json`, and the Rust app never reads these.
const ELECTRON_FEEDS = ["latest.yml", "latest-mac.yml", "latest-linux.yml"]

// A 2.x version brings back the Electron feeds, a 3.x one the Rust app's: each kind of installed app follows only its own.
export const FEEDS = [APP_UPDATE_MANIFEST, ...ELECTRON_FEEDS]

async function feedsOf(downloads: Bucket, version: string): Promise<string[]> {
  const held: string[] = []

  for (const feed of FEEDS) {
    if (await has(downloads, objectKey(version, feed))) {
      held.push(feed)
    }
  }

  if (held.length === 0) {
    throw new Error(
      `${downloads.name} holds no feed for ${version}: nothing to point a channel at.`
    )
  }

  return held
}

const PARTS = ["agent", "app", "both"] as const

export type Part = (typeof PARTS)[number]

// Since 3.0 the two halves are separate programs: a faulty Rust agent rolls back to Go 2.7 without taking the app with it.
export function partOf(argv: readonly string[]): Part {
  const named = argumentOf(argv, "only") ?? "both"

  if (!(PARTS as readonly string[]).includes(named)) {
    throw new Error(`--only=${named}: agent, app, or nothing for both.`)
  }

  return named as Part
}

async function promoteFeeds(
  downloads: Bucket,
  feeds: readonly string[],
  version: string,
  channel: string
): Promise<void> {
  const temp = mkdtempSync(path.join(tmpdir(), "pupitre-promote-"))

  try {
    for (const feed of feeds) {
      const local = path.join(temp, feed)

      await get(downloads, objectKey(version, feed), local)
      await put(downloads, channelKey(channel, feed), local)
    }
  } finally {
    rmSync(temp, { force: true, recursive: true })
  }
}

export async function promoteCommand(
  argv: readonly string[],
  env: NodeJS.ProcessEnv = process.env
): Promise<void> {
  const dryRun = hasFlag(argv, "dry-run")
  const channel = argumentOf(argv, "channel") ?? "stable"
  const requested = argumentOf(argv, "version")
  const part = partOf(argv)

  if (!requested) {
    throw new Error("--version=X.Y.Z names the version to promote.")
  }

  const version = requested.replace(LEADING_V_RE, "")
  const platform = platformFromEnv(variable(env, "platform"), env, dryRun)
  const downloads = bucket(variable(env, "downloadsBucket"), env, dryRun)
  const feeds = part === "agent" ? [] : await feedsOf(downloads, version)

  if (part !== "app") {
    await promoteAgent(platform, version, channel)
  }

  if (part !== "agent") {
    await promoteApp(platform, version, channel)
    await promoteFeeds(downloads, feeds, version, channel)
  }

  say(`${version} is ${channel} on ${platform.url} (${part})`)
}
