import { describe, expect, it } from "bun:test"
import { artefactOf, channelKey, downloadUrl, objectKey } from "./artefacts"
import { AppReleasePublishSchema } from "./index"

describe("what a file of the app's release is", () => {
  it("reads the installers a person downloads", () => {
    expect(artefactOf("Pupitre-3.0.0-universal.dmg")).toEqual({
      arch: "universal",
      file: "Pupitre-3.0.0-universal.dmg",
      format: "dmg",
      installer: true,
      os: "macos",
      update: false,
    })
    expect(artefactOf("Pupitre-3.0.0-amd64.deb")).toMatchObject({
      arch: "x64",
      installer: true,
      os: "linux",
      update: false,
    })
  })

  it("reads what an installed app replaces itself with", () => {
    expect(artefactOf("Pupitre-3.0.0-universal.app.tar.gz")).toMatchObject({
      arch: "universal",
      format: "tar.gz",
      installer: false,
      os: "macos",
      update: true,
    })
    expect(artefactOf("Pupitre-3.0.0-x64.exe")).toMatchObject({
      installer: true,
      os: "windows",
      update: true,
    })
    expect(artefactOf("Pupitre-3.0.0-beta.1-x64.AppImage")).toMatchObject({
      arch: "x64",
      installer: true,
      os: "linux",
      update: true,
    })
  })

  it("leaves out a file that names no machine, a signature, or a path", () => {
    for (const file of [
      "Pupitre-3.0.0.dmg",
      "Pupitre-3.0.0-sparc.deb",
      "Pupitre-3.0.0-x64.exe.sig",
      "release.json",
      "latest-mac.yml",
      "Pupitre-3.0.0-arm64.zip",
      "../Pupitre-3.0.0-x64.exe",
    ]) {
      expect([file, artefactOf(file)]).toEqual([file, null])
    }
  })

  it("declares to the platform only formats its publication accepts", () => {
    for (const file of [
      "Pupitre-3.0.0-universal.dmg",
      "Pupitre-3.0.0-x64.exe",
      "Pupitre-3.0.0-x64.AppImage",
      "Pupitre-3.0.0-amd64.deb",
    ]) {
      const artefact = artefactOf(file)

      expect(
        AppReleasePublishSchema.safeParse({
          arch: artefact?.arch,
          bytes: 1,
          format: artefact?.format,
          notes: "n",
          os: artefact?.os,
          r2_key: objectKey("3.0.0", file),
          sha256: "a".repeat(64),
          signature: "s",
          version: "3.0.0",
        }).success
      ).toBe(true)
    }
  })
})

describe("where an app file lives", () => {
  it("keeps each version in its folder and each channel's feed in its own", () => {
    expect(objectKey("3.0.0", "release.json")).toBe("app/3.0.0/release.json")
    expect(channelKey("stable", "release.json")).toBe("app/stable/release.json")
    expect(
      downloadUrl("https://dl.example/", "3.0.0", "Pupitre-3.0.0-x64.exe")
    ).toBe("https://dl.example/app/3.0.0/Pupitre-3.0.0-x64.exe")
  })
})
