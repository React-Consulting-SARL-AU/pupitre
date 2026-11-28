import { spawnSync } from "node:child_process"
import { chmodSync, existsSync, mkdirSync, readFileSync } from "node:fs"
import { arch as hostArch, platform as hostPlatform } from "node:os"
import path from "node:path"
import { PROTOCOL_VERSION } from "../../packages/shared/src/agent-protocol/envelope"
import { hasFlag, releasePublicKey, say, variable } from "./cli"
import {
  type AgentPublication,
  declareAgent,
  platformFromEnv,
} from "./platform"
import { type Bucket, bucket, get, keys, put } from "./r2"
import { run } from "./shell"

// The platform holds the hashes of a version's first declaration, so a version already in the bucket is reused, never rebuilt.
const ROOT = path.resolve(import.meta.dir, "../..")

export const AGENT_DIR = path.join(ROOT, "apps/agent-rs")

export const AGENT_DIST = path.join(AGENT_DIR, "dist/release")

export const ARCHES = ["amd64", "arm64"] as const

export const AGENT_FILES = [
  ...ARCHES.map((arch) => `pupitred-linux-${arch}`),
  "release.json",
  "publications.json",
]

function binaryPath(arch: string): string {
  return path.join(AGENT_DIST, `pupitred-linux-${arch}`)
}

// A binary under emulation proves nothing: a Linux host of the other architecture leaves it to its own runner.
function runner(arch: string): ((argv: string[]) => string) | null {
  const host = hostArch() === "x64" ? "amd64" : hostArch()

  if (hostPlatform() === "linux") {
    return host === arch ? (argv) => run(argv, { capture: true }) : null
  }

  if (spawnSync("docker", ["version"], { stdio: "ignore" }).status !== 0) {
    return null
  }

  return (argv) =>
    run(
      [
        "docker",
        "run",
        "--rm",
        `--platform=linux/${arch}`,
        "-v",
        `${AGENT_DIST}:/dist:ro`,
        "alpine:3.20",
        ...argv.map((one) => one.replace(AGENT_DIST, "/dist")),
      ],
      { capture: true }
    )
}

function smoke(version: string, publicKey: string): void {
  for (const arch of ARCHES) {
    const binary = binaryPath(arch)
    const bytes = readFileSync(binary)

    if (!bytes.includes(publicKey)) {
      throw new Error(
        `${binary} does not carry the release public key: it could never be updated.`
      )
    }

    const exec = runner(arch)

    if (!exec) {
      say(`${binary}: not run here (${hostPlatform()}/${hostArch()})`)

      continue
    }

    chmodSync(binary, 0o755)

    const said = exec([binary, "version"]).trim()

    if (said !== `pupitred ${version}`) {
      throw new Error(
        `${binary} says "${said}", expected "pupitred ${version}".`
      )
    }

    const hello = exec([
      "sh",
      "-c",
      `echo '${helloFrom(version)}' | ${binary} serve`,
    ])

    if (!hello.includes('"ok":true')) {
      throw new Error(`${binary} does not answer hello.`)
    }
  }
}

// The app of the same release: an agent refuses an app below its compatibility floor.
export function helloFrom(version: string): string {
  return JSON.stringify({
    id: 1,
    cmd: "hello",
    params: { app_version: version, protocol: PROTOCOL_VERSION },
  })
}

// Signed by a key the apps do not carry, a release would install nowhere and say nothing useful.
export function refuseForeignKey(derived: string, trusted: string): void {
  if (derived !== trusted) {
    throw new Error(
      `the release private key's public half is ${derived}, the apps trust ${trusted}: nothing it signs would install.`
    )
  }
}

async function alreadyBuilt(version: string, vault: Bucket): Promise<boolean> {
  if (!vault.client) {
    return false
  }

  return await vault.client.exists(keys.agent(version, "publications.json"))
}

async function takeBuilt(version: string, vault: Bucket): Promise<void> {
  mkdirSync(AGENT_DIST, { recursive: true })

  for (const file of AGENT_FILES) {
    await get(vault, keys.agent(version, file), path.join(AGENT_DIST, file))
  }
}

export async function buildAgent(
  env: NodeJS.ProcessEnv,
  dryRun: boolean
): Promise<void> {
  const version = variable(env, "version")
  const vault = bucket(variable(env, "agentBucket"), env, dryRun)

  if (await alreadyBuilt(version, vault)) {
    say(
      `agent ${version} is already built: taken from ${vault.name}, not rebuilt`
    )
    await takeBuilt(version, vault)

    return
  }

  const derived = run(["bun", "run", "--silent", "release:public-key"], {
    capture: true,
    cwd: AGENT_DIR,
    dryRun,
  }).trim()

  if (!dryRun) {
    refuseForeignKey(derived, releasePublicKey(env))
  }

  run(["bun", "run", "release"], { cwd: AGENT_DIR, dryRun })

  if (dryRun) {
    return
  }

  for (const file of AGENT_FILES) {
    if (!existsSync(path.join(AGENT_DIST, file))) {
      throw new Error(`${file} was not produced by the agent build.`)
    }
  }

  smokeAgent(env)
}

export function smokeAgent(env: NodeJS.ProcessEnv): void {
  smoke(variable(env, "version"), releasePublicKey(env))
}

export function readAgentPublications(file: string): AgentPublication[] {
  const publications = JSON.parse(
    readFileSync(file, "utf8")
  ) as AgentPublication[]

  if (!Array.isArray(publications) || publications.length === 0) {
    throw new Error(`${file} declares no binary.`)
  }

  return publications
}

// The bucket first: the platform hands out a signed URL as soon as the row exists.
export async function publishAgent(
  env: NodeJS.ProcessEnv,
  dryRun: boolean
): Promise<void> {
  const version = variable(env, "version")
  const vault = bucket(variable(env, "agentBucket"), env, dryRun)
  const platform = platformFromEnv(variable(env, "platform"), env, dryRun)

  for (const file of AGENT_FILES) {
    await put(vault, keys.agent(version, file), path.join(AGENT_DIST, file))
  }

  const declarations = path.join(AGENT_DIST, "publications.json")

  for (const publication of dryRun && !existsSync(declarations)
    ? []
    : readAgentPublications(declarations)) {
    await declareAgent(platform, publication)
  }

  say(`agent ${version} published to ${platform.url}`)
}

export async function agentCommand(
  argv: readonly string[],
  env: NodeJS.ProcessEnv = process.env
): Promise<void> {
  const dryRun = hasFlag(argv, "dry-run")
  const step = argv.find((value) => !value.startsWith("--"))

  switch (step) {
    case "build":
      await buildAgent(env, dryRun)
      return
    case "smoke":
      smokeAgent(env)
      return
    case "publish":
      await publishAgent(env, dryRun)
      return
    default:
      throw new Error("usage: release agent <build|smoke|publish> [--dry-run]")
  }
}
