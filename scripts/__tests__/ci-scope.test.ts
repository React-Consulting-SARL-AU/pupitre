import { describe, expect, test } from "bun:test"
import { readdirSync, readFileSync } from "node:fs"
import path from "node:path"
import { scopeOf } from "../ci-scope"

const ROOT = path.resolve(import.meta.dir, "../..")
const CRATES = "apps/desktop-rs/crates"
const OUTSIDE_PATH = /"((?:\.\.\/){3,}[^"]+)"/g
const WORKSPACE_FILE = /^(apps|packages)\//

describe("what a change reaches", () => {
  test("leaves both Rust workspaces out of a site, console or docs change", () => {
    expect(
      scopeOf([
        "apps/site/src/content/blog/en/post.mdx",
        "apps/web/src/router.tsx",
        "packages/api/src/index.ts",
        "docs/monorepo.md",
      ])
    ).toEqual({ agent: false, app: false })
  })

  test("runs the app alone for its own folder and the design sources", () => {
    for (const file of [
      "apps/desktop-rs/crates/app/src/main.rs",
      "packages/design/src/tokens.css",
    ]) {
      expect(scopeOf([file])).toEqual({ agent: false, app: true })
    }
  })

  test("runs the agent alone for a change of its code", () => {
    expect(scopeOf(["apps/agent-rs/crates/state/src/git.rs"])).toEqual({
      agent: true,
      app: false,
    })
  })

  test("runs both for the contract the app is generated from", () => {
    expect(scopeOf(["apps/agent-rs/contract/schema.json"])).toEqual({
      agent: true,
      app: true,
    })
  })

  test("runs both when the pipeline or the toolchain moves", () => {
    for (const file of [
      ".github/workflows/ci.yml",
      ".github/actions/rust/action.yml",
      "scripts/ci-scope.ts",
      "package.json",
    ]) {
      expect(scopeOf([file])).toEqual({ agent: true, app: true })
    }
  })

  test("matches whole path segments", () => {
    expect(
      scopeOf(["apps/web/package.json", "apps/agent-rs-notes/a.md"])
    ).toEqual({ agent: false, app: false })
  })
})

describe("the app's reads outside its folder", () => {
  test("all start the app's jobs", () => {
    const sources = readdirSync(path.join(ROOT, CRATES), {
      encoding: "utf8",
      recursive: true,
    }).filter((file) => file.endsWith(".rs"))

    const reads = sources.flatMap((file) => {
      const source = path.join(ROOT, CRATES, file)
      const crate = path.join(ROOT, CRATES, file.split(path.sep)[0] ?? "")
      const from = file.endsWith("build.rs") ? crate : path.dirname(source)

      return [...readFileSync(source, "utf8").matchAll(OUTSIDE_PATH)]
        .map(([, target]) => path.resolve(from, target ?? ""))
        .map((target) => path.relative(ROOT, target))
        .filter((target) => WORKSPACE_FILE.test(target))
    })

    expect(reads.length).toBeGreaterThan(0)
    expect(reads.filter((target) => !scopeOf([target]).app)).toEqual([])
  })
})
