declare const __RC_BUILD_SHA__: string | null | undefined

export function buildRelease(): string | undefined {
  if (typeof __RC_BUILD_SHA__ === "undefined") {
    return
  }

  return __RC_BUILD_SHA__ ?? undefined
}
