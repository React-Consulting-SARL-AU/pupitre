import { createHash, createPrivateKey, type KeyObject, sign } from "node:crypto"
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs"
import path from "node:path"
import {
  APP_UPDATE_MANIFEST,
  type AppUpdateBuild,
  type AppUpdateManifest,
  AppUpdateManifestSchema,
  DESKTOP_SYSTEMS,
  signedAppMessage,
} from "../../packages/shared/src/releases"
import {
  type AppArtefact,
  artefactOf,
  channelKey,
  downloadUrl,
  objectKey,
} from "../../packages/shared/src/releases/artefacts"
import { NOTES_LOCALE, readEntry } from "../release-notes"
import { hasFlag, say, VARIABLES, variable } from "./cli"
import { type AppPublication, declareApp, platformFromEnv } from "./platform"
import { type Bucket, bucket, keys, put } from "./r2"

// Runner only: the release key lives in the runner's secrets, never on a workstation.
const ROOT = path.resolve(import.meta.dir, "../..")

const WORK_DIR = path.join(ROOT, "apps/desktop-rs/target/publish")

const ED25519_PKCS8_PREFIX = "302e020100300506032b657004220420"

const SEED_BYTES = 32

// The raw 64-byte Ed25519 key wrapped as the PKCS#8 Node expects.
export function releaseKey(encoded: string): KeyObject {
  const raw = Buffer.from(encoded, "base64")

  if (raw.length !== 2 * SEED_BYTES) {
    throw new Error(`${VARIABLES.privateKey} is not an Ed25519 private key.`)
  }

  return createPrivateKey({
    format: "der",
    key: Buffer.concat([
      Buffer.from(ED25519_PKCS8_PREFIX, "hex"),
      raw.subarray(0, SEED_BYTES),
    ]),
    type: "pkcs8",
  })
}

export function signArtefact(
  key: KeyObject,
  version: string,
  os: string,
  arch: string,
  sha256: string
): string {
  return sign(
    null,
    Buffer.from(signedAppMessage(version, os, arch, sha256)),
    key
  ).toString("base64")
}

interface Publish {
  version: string
  channel: string
  notes: string
  base: string
  key: KeyObject | null
  bucket: Bucket
}

// Each system must leave what its installed apps update from: a missing one is a build job that handed nothing over.
export function requireEverySystem(
  files: readonly string[],
  version: string
): void {
  const updated = new Set(
    files
      .map(artefactOf)
      .filter((artefact) => artefact?.update)
      .map((artefact) => artefact?.os)
  )
  const missing = DESKTOP_SYSTEMS.filter((system) => !updated.has(system))

  if (missing.length > 0) {
    throw new Error(
      `${missing.join(", ")} left no update in ${WORK_DIR}: a system left no app for ${version}.`
    )
  }
}

function stagedFiles(version: string, dryRun: boolean): string[] {
  if (dryRun) {
    mkdirSync(WORK_DIR, { recursive: true })

    return []
  }

  const files = readdirSync(WORK_DIR).sort()

  requireEverySystem(files, version)

  return files
}

export interface Signed {
  artefact: AppArtefact
  bytes: number
  sha256: string
  signature: string
}

async function publishSigned(
  artefact: AppArtefact,
  settings: Publish
): Promise<Signed> {
  const local = path.join(WORK_DIR, artefact.file)
  const content = readFileSync(local)
  const sha256 = createHash("sha256").update(content).digest("hex")
  const signature = settings.key
    ? signArtefact(
        settings.key,
        settings.version,
        artefact.os,
        artefact.arch,
        sha256
      )
    : ""

  writeFileSync(`${local}.sig`, `${signature}\n`)
  await put(settings.bucket, objectKey(settings.version, artefact.file), local)
  await put(
    settings.bucket,
    objectKey(settings.version, `${artefact.file}.sig`),
    `${local}.sig`
  )

  return { artefact, bytes: content.byteLength, sha256, signature }
}

function publicationOf(signed: Signed, settings: Publish): AppPublication {
  return {
    arch: signed.artefact.arch,
    bytes: signed.bytes,
    channel: settings.channel,
    format: signed.artefact.format,
    notes: settings.notes,
    os: signed.artefact.os,
    r2_key: objectKey(settings.version, signed.artefact.file),
    sha256: signed.sha256,
    signature: signed.signature,
    version: settings.version,
  }
}

export function updateManifest(
  version: string,
  notes: string,
  base: string,
  signed: readonly Signed[]
): AppUpdateManifest {
  const builds: AppUpdateBuild[] = signed
    .filter((one) => one.artefact.update)
    .map((one) => ({
      arch: one.artefact.arch,
      bytes: one.bytes,
      format: one.artefact.format as AppUpdateBuild["format"],
      os: one.artefact.os,
      sha256: one.sha256,
      signature: one.signature,
      url: downloadUrl(base, version, one.artefact.file),
    }))

  return AppUpdateManifestSchema.parse({ builds, notes, version })
}

// The version's folder first, the channel's last: an app reads the channel, and must find every file it names.
async function publishManifest(
  signed: readonly Signed[],
  settings: Publish,
  dryRun: boolean
): Promise<void> {
  const local = path.join(WORK_DIR, APP_UPDATE_MANIFEST)

  if (!dryRun) {
    const manifest = updateManifest(
      settings.version,
      settings.notes,
      settings.base,
      signed
    )

    writeFileSync(local, `${JSON.stringify(manifest, null, 2)}\n`)
  }

  await put(
    settings.bucket,
    objectKey(settings.version, APP_UPDATE_MANIFEST),
    local
  )
  await put(
    settings.bucket,
    channelKey(settings.channel, APP_UPDATE_MANIFEST),
    local
  )
}

export async function publishApp(
  env: NodeJS.ProcessEnv,
  dryRun: boolean
): Promise<void> {
  const version = variable(env, "version")
  const vault = bucket(variable(env, "agentBucket"), env, dryRun)
  const settings: Publish = {
    base: variable(env, "downloadsUrl"),
    bucket: bucket(variable(env, "downloadsBucket"), env, dryRun),
    channel: variable(env, "channel"),
    key:
      dryRun && !env[VARIABLES.privateKey]
        ? null
        : releaseKey(variable(env, "privateKey")),
    notes: readEntry(NOTES_LOCALE, version).body,
    version,
  }
  const platform = platformFromEnv(variable(env, "platform"), env, dryRun)
  const artefacts = stagedFiles(version, dryRun)
    .map(artefactOf)
    .filter((artefact) => artefact !== null)

  const signed: Signed[] = []

  for (const artefact of artefacts) {
    signed.push(await publishSigned(artefact, settings))
  }

  const publications = signed
    .filter((one) => one.artefact.installer)
    .map((one) => publicationOf(one, settings))

  for (const publication of publications) {
    await declareApp(platform, publication)
  }

  await publishManifest(signed, settings, dryRun)

  const declarations = path.join(WORK_DIR, "publications.json")

  writeFileSync(declarations, `${JSON.stringify(publications, null, 2)}\n`)
  await put(vault, keys.appDeclarations(version), declarations)

  say(
    `app ${version}: ${publications.length} installers declared, ${signed.length - publications.length} update archives beside them, ${settings.channel} feed written to ${settings.base}`
  )
}

export async function appCommand(
  argv: readonly string[],
  env: NodeJS.ProcessEnv = process.env
): Promise<void> {
  const step = argv.find((value) => !value.startsWith("--"))

  if (step !== "publish") {
    throw new Error("usage: release app publish [--dry-run]")
  }

  await publishApp(env, hasFlag(argv, "dry-run"))
}
