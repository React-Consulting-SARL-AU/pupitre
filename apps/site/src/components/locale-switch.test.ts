import { describe, expect, it } from "vitest"
import { render } from "../test/render"
import LocaleSwitch from "./LocaleSwitch.astro"

const ENGLISH_CURRENT =
  /<a href="\/pricing\/" hreflang="en" lang="en" aria-current="true"[^>]*>en<\/a>/
const FRENCH_LINK =
  /<a href="\/fr\/pricing\/" hreflang="fr" lang="fr" class="[^"]*">fr<\/a>/
const FRENCH_CURRENT =
  /<a href="\/fr\/pricing\/" hreflang="fr" lang="fr" aria-current="true"[^>]*>fr<\/a>/
const ENGLISH_LINK =
  /<a href="\/pricing\/" hreflang="en" lang="en" class="[^"]*">en<\/a>/

describe("LocaleSwitch", () => {
  it("shows both languages and marks English as current on an English page", async () => {
    const html = await render(LocaleSwitch, { path: "/pricing/" })

    expect(html).toContain('<legend class="sr-only">Language</legend>')
    expect(html).toMatch(ENGLISH_CURRENT)
    expect(html).toMatch(FRENCH_LINK)
  })

  it("links to the translation a page names, whatever its slug", async () => {
    const html = await render(LocaleSwitch, {
      path: "/blog/claude-code-on-a-vps/",
      props: { href: "/fr/blog/claude-code-sur-un-vps/" },
    })

    expect(html).toContain(
      '<a href="/fr/blog/claude-code-sur-un-vps/" hreflang="fr"'
    )
  })

  it("marks French as current and links back to English from a French page", async () => {
    const html = await render(LocaleSwitch, { path: "/fr/pricing/" })

    expect(html).toContain('<legend class="sr-only">Langue</legend>')
    expect(html).toMatch(FRENCH_CURRENT)
    expect(html).toMatch(ENGLISH_LINK)
  })
})
