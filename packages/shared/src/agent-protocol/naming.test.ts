import { describe, expect, it } from "bun:test"
import { affixedName, bareName, numberedName } from "./naming"
import fixtures from "./naming.fixtures.json"

describe("the affixes of a name", () => {
  for (const { name, subdomain, affixed, bare, ...naming } of fixtures.cases) {
    it(`${name}: ${subdomain}`, () => {
      expect(affixedName(subdomain, naming)).toBe(affixed)
      expect(bareName(subdomain, naming)).toBe(bare)
      expect(bareName(bare, naming)).toBe(bare)

      if (affixed !== null) {
        expect(affixedName(affixed, naming)).toBe(affixed)
      }
    })
  }

  for (const {
    name,
    subdomain,
    rank,
    expect: wanted,
    ...naming
  } of fixtures.numbered) {
    it(`numbers a name ${name}`, () => {
      expect(numberedName(subdomain, rank, naming)).toBe(wanted)
    })
  }
})
