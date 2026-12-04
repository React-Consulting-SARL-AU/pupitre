import { spawnSync } from "node:child_process"
import { fileURLToPath } from "node:url"

const ROOT = fileURLToPath(new URL("..", import.meta.url))

export function resolveBuildCommitSha(): string | null {
  const fromBuild = process.env.WORKERS_CI_COMMIT_SHA

  if (fromBuild) {
    return fromBuild
  }

  const result = spawnSync("git", ["rev-parse", "HEAD"], {
    cwd: ROOT,
    encoding: "utf8",
  })

  if (result.status !== 0) {
    return null
  }

  return result.stdout.trim() || null
}

if (import.meta.main) {
  process.stdout.write(JSON.stringify(resolveBuildCommitSha()))
}
