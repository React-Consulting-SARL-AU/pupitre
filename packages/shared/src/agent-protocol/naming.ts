import type { ProjectNaming } from "./state"

export const NAME_LABEL_MAX = 63

const OUTER_DASHES_RE = /^-+|-+$/g

function trimmed(value: string): string {
  return value.replace(OUTER_DASHES_RE, "")
}

function edges(
  name: string,
  first: (label: string) => string,
  last: (label: string) => string
): string {
  const labels = name.split(".")

  labels[0] = first(labels[0] ?? "")
  labels[labels.length - 1] = last(labels.at(-1) ?? "")

  return labels.join(".")
}

function withPrefix(label: string, prefix: string): string {
  const follows =
    prefix === "" || label === prefix || label.startsWith(`${prefix}-`)

  return follows ? label : `${prefix}-${label}`
}

function withSuffix(label: string, suffix: string): string {
  const follows =
    suffix === "" || label === suffix || label.endsWith(`-${suffix}`)

  return follows ? label : `${label}-${suffix}`
}

function withoutPrefix(label: string, prefix: string): string {
  let bare = label

  while (prefix !== "" && bare.startsWith(`${prefix}-`)) {
    bare = trimmed(bare.slice(prefix.length))
  }

  return bare
}

function withoutSuffix(label: string, suffix: string): string {
  let bare = label

  while (suffix !== "" && bare.endsWith(`-${suffix}`)) {
    bare = trimmed(bare.slice(0, -suffix.length))
  }

  return bare
}

// Null when the affixes make a label longer than DNS carries.
export function affixedName(
  name: string,
  naming: ProjectNaming
): string | null {
  const affixed = edges(
    name,
    (label) => withPrefix(label, trimmed(naming.prefix)),
    (label) => withSuffix(label, trimmed(naming.suffix))
  )

  const tooLong = affixed
    .split(".")
    .some((label) => label.length > NAME_LABEL_MAX)

  return tooLong && affixed !== name ? null : affixed
}

export function bareName(name: string, naming: ProjectNaming): string {
  return edges(
    name,
    (label) => withoutPrefix(label, trimmed(naming.prefix)),
    (label) => withoutSuffix(label, trimmed(naming.suffix))
  )
}

// The number of a taken name goes before its suffix: shop-2-dev.
export function numberedName(
  name: string,
  rank: number,
  naming: ProjectNaming
): string | null {
  const bare = bareName(name, naming)

  return affixedName(rank > 1 ? `${bare}-${rank}` : bare, naming)
}
