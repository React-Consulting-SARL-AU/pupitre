import { existsSync, readFileSync } from "node:fs"
import { readdir, rm } from "node:fs/promises"
import path from "node:path"
import { fileURLToPath } from "node:url"
import { parseArgs } from "node:util"
import { spawnSync, which } from "bun"
import { resolveBuildCommitSha } from "./build-commit-sha"

interface TSentryConfig {
  org: string
  projects: Record<string, string>
  url?: string
}

const ROOT = fileURLToPath(new URL("..", import.meta.url))
const DEFAULT_SENTRY_URL = "https://de.sentry.io/"

const { values } = parseArgs({
  options: {
    app: { type: "string" },
    "delete-maps": { type: "boolean", default: false },
    directory: { type: "string", multiple: true },
  },
})

const directories = (values.directory ?? []).map((directory) =>
  path.resolve(directory)
)
const isWorkersBuild = process.env.WORKERS_CI === "1"

function fail(message: string): never {
  console.error(`[sourcemaps] ${message}`)
  process.exit(1)
}

function readSentryConfig(): TSentryConfig {
  const configPath = path.join(ROOT, "rc.config.json")
  const config = JSON.parse(readFileSync(configPath, "utf8")) as {
    sentry?: TSentryConfig
  }

  if (!config.sentry) {
    fail("rc.config.json has no sentry key")
  }

  return config.sentry
}

function sentryCli(): string {
  const binDirectories = [process.cwd(), ROOT].map((directory) =>
    path.join(directory, "node_modules", ".bin")
  )
  const binary = which("sentry-cli", {
    PATH: binDirectories.join(path.delimiter),
  })

  if (!binary) {
    fail("sentry-cli not found: declare @sentry/cli in the app being built")
  }

  return binary
}

function runSentryCli(args: string[], sentryUrl: string): void {
  const result = spawnSync([sentryCli(), ...args], {
    env: { ...process.env, SENTRY_URL: sentryUrl },
    stdio: ["inherit", "inherit", "inherit"],
  })

  if (result.exitCode !== 0) {
    fail(`sentry-cli ${args.slice(0, 2).join(" ")} failed`)
  }
}

async function removeSourceMaps(directory: string): Promise<number> {
  let removed = 0

  for (const entry of await readdir(directory, { withFileTypes: true })) {
    const entryPath = path.join(directory, entry.name)

    if (entry.isDirectory()) {
      removed += await removeSourceMaps(entryPath)
    } else if (entry.name.endsWith(".map")) {
      await rm(entryPath)
      removed += 1
    }
  }

  return removed
}

function upload(sentry: TSentryConfig, project: string): string {
  const release = resolveBuildCommitSha()

  if (!release) {
    fail("cannot resolve the release: no WORKERS_CI_COMMIT_SHA and no git HEAD")
  }

  const sentryUrl = sentry.url ?? DEFAULT_SENTRY_URL

  runSentryCli(["sourcemaps", "inject", ...directories], sentryUrl)
  runSentryCli(
    [
      "sourcemaps",
      "upload",
      "--org",
      sentry.org,
      "--project",
      project,
      "--release",
      release,
      ...directories,
    ],
    sentryUrl
  )

  return release
}

async function main(): Promise<void> {
  const sentry = readSentryConfig()
  const project = values.app ? sentry.projects[values.app] : undefined

  if (!project || directories.length === 0) {
    fail(
      `usage: --app <${Object.keys(sentry.projects).join("|")}> --directory <dir> [--directory <dir>] [--delete-maps]`
    )
  }

  const missing = directories.filter((directory) => !existsSync(directory))

  if (missing.length > 0) {
    fail(`missing build output: ${missing.join(", ")}`)
  }

  if (process.env.SENTRY_AUTH_TOKEN) {
    const release = upload(sentry, project)

    console.log(`[sourcemaps] ${project}@${release} uploaded to Sentry`)
  } else if (isWorkersBuild) {
    fail(
      "SENTRY_AUTH_TOKEN not set on this build trigger: production errors would reach Sentry unreadable"
    )
  } else {
    console.log(
      "[sourcemaps] SENTRY_AUTH_TOKEN unset, skipping the Sentry upload"
    )
  }

  // Runs uploaded or not: a map left in public assets serves the application source.
  if (values["delete-maps"]) {
    let removed = 0

    for (const directory of directories) {
      removed += await removeSourceMaps(directory)
    }

    console.log(`[sourcemaps] removed ${removed} local .map file(s)`)
  }
}

await main()
