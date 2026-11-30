import { spawnSync } from "node:child_process"
import { appendFileSync } from "node:fs"

const PIPELINE = [
  ".github/actions",
  ".github/workflows/ci.yml",
  "package.json",
  "scripts/ci-scope.ts",
]

const WORKSPACE_PATHS = {
  agent: ["apps/agent-rs"],
  app: ["apps/desktop-rs", "apps/agent-rs/contract", "packages/design/src"],
}

export type TScope = Record<keyof typeof WORKSPACE_PATHS, boolean>

export function scopeOf(files: readonly string[]): TScope {
  const reaches = (paths: readonly string[]) =>
    files.some((file) =>
      [...PIPELINE, ...paths].some((entry) =>
        `${file}/`.startsWith(`${entry}/`)
      )
    )

  return {
    agent: reaches(WORKSPACE_PATHS.agent),
    app: reaches(WORKSPACE_PATHS.app),
  }
}

// Without a range, as in a release, everything runs.
function changedFiles(range: string): string[] {
  const result = spawnSync(
    "git",
    ["diff", "--name-only", "--no-renames", "-z", range],
    { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 }
  )

  if (result.status !== 0) {
    throw new Error(`git diff ${range} failed: ${result.stderr}`)
  }

  return result.stdout.split("\0").filter(Boolean)
}

function main(range: string | undefined): void {
  const scope = range
    ? scopeOf(changedFiles(range))
    : { agent: true, app: true }
  const output = `agent=${scope.agent}\napp=${scope.app}\n`

  process.stdout.write(output)

  if (process.env.GITHUB_OUTPUT) {
    appendFileSync(process.env.GITHUB_OUTPUT, output)
  }
}

if (import.meta.main) {
  main(process.argv[2])
}
