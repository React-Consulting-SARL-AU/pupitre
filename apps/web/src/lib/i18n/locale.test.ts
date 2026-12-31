import { describe, expect, it } from "bun:test"
import { browserLocale, localeFromHeader, requestLocale } from "./locale"

describe("la langue du navigateur", () => {
  it("suit le choix gardé dans le cookie", () => {
    expect(browserLocale("pupitre_locale=en", ["fr-FR"])).toBe("en")
  })

  it("sans choix, parle la langue que le rendu serveur a tirée de l'Accept-Language", () => {
    const languages = ["fr-FR", "en-US"]

    expect(browserLocale("", languages)).toBe(
      localeFromHeader(languages.join(","))
    )
    expect(browserLocale("", languages)).toBe("fr")
  })
})

describe("la langue d'une requête", () => {
  it("suit le cookie avant l'Accept-Language", () => {
    const headers = new Headers({
      "accept-language": "fr-FR",
      cookie: "pupitre_locale=en",
    })

    expect(requestLocale(headers)).toBe("en")

    headers.delete("cookie")

    expect(requestLocale(headers)).toBe("fr")
  })
})
