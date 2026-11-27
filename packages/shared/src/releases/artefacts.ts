import type { DesktopArchitecture, DesktopSystem } from "./index"

export interface AppArtefact {
  file: string
  os: DesktopSystem
  arch: DesktopArchitecture
  format: string
  // Declared to the platform: what a person downloads and installs.
  installer: boolean
  // Named in `release.json`: what an installed app replaces itself with.
  update: boolean
}

interface Kind {
  suffix: string
  os: DesktopSystem
  format: string
  installer: boolean
  update: boolean
}

// Longest suffix first: `.app.tar.gz` must not be read as some other `.gz`.
const KINDS: readonly Kind[] = [
  {
    suffix: ".app.tar.gz",
    os: "macos",
    format: "tar.gz",
    installer: false,
    update: true,
  },
  {
    suffix: ".AppImage",
    os: "linux",
    format: "AppImage",
    installer: true,
    update: true,
  },
  {
    suffix: ".dmg",
    os: "macos",
    format: "dmg",
    installer: true,
    update: false,
  },
  {
    suffix: ".exe",
    os: "windows",
    format: "exe",
    installer: true,
    update: true,
  },
  {
    suffix: ".deb",
    os: "linux",
    format: "deb",
    installer: true,
    update: false,
  },
]

// Debian says `amd64` where the platform keeps `x64`.
const ARCHITECTURES: Readonly<Record<string, DesktopArchitecture>> = {
  x64: "x64",
  amd64: "x64",
  x86_64: "x64",
  arm64: "arm64",
  aarch64: "arm64",
  universal: "universal",
}

const NAME_RE = /^[^/\\]+$/

const TRAILING_SLASH_RE = /\/+$/

function archOf(stem: string): DesktopArchitecture | null {
  const token = stem.slice(stem.lastIndexOf("-") + 1)

  return ARCHITECTURES[token] ?? null
}

// A file whose name does not state its machine is not published: the download page must name it.
export function artefactOf(file: string): AppArtefact | null {
  if (!NAME_RE.test(file)) {
    return null
  }

  const kind = KINDS.find((candidate) => file.endsWith(candidate.suffix))

  if (!kind) {
    return null
  }

  const arch = archOf(file.slice(0, -kind.suffix.length))

  if (!arch) {
    return null
  }

  return {
    arch,
    file,
    format: kind.format,
    installer: kind.installer,
    os: kind.os,
    update: kind.update,
  }
}

// A published version never moves: one folder per version.
export function objectKey(version: string, file: string): string {
  return `app/${version}/${file}`
}

export function channelKey(channel: string, file: string): string {
  return `app/${channel}/${file}`
}

export function downloadUrl(
  base: string,
  version: string,
  file: string
): string {
  return `${base.replace(TRAILING_SLASH_RE, "")}/${objectKey(version, file)}`
}
