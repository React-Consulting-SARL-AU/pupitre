import { createRequire } from "node:module"
import path from "node:path"

type TWrangler = typeof import("wrangler")

// Workers Builds installs with --filter: wrangler lives in the app's node_modules, not beside this script.
function wranglerOf(appDir: string): TWrangler {
  return createRequire(path.join(appDir, "package.json"))("wrangler")
}

// Workers Builds has no `.env`: public build-time values come from the vars of the Wrangler environment being built.
export function readDeployedPublicEnv(
  appDir: string,
  prefix: string,
  environment = process.env.CLOUDFLARE_ENV
): Record<string, string> {
  const config = wranglerOf(appDir).unstable_readConfig(
    { config: path.join(appDir, "wrangler.jsonc"), env: environment },
    { hideWarnings: true }
  )

  const entries = Object.entries(config.vars).filter(
    (entry): entry is [string, string] =>
      entry[0].startsWith(prefix) &&
      typeof entry[1] === "string" &&
      entry[1] !== ""
  )

  return Object.fromEntries(entries)
}
