import { browserErrorOptions } from "./browser"
import { buildRelease } from "./build-release"

export type TErrorReportingFront = "site" | "web"

export interface TErrorReportingOptions {
  dsn: string | undefined
  front: TErrorReportingFront
}

let loading: Promise<void> | null = null

// Only a production build carries a DSN; the SDK stays out of the entry bundle and only `init` is imported.
export function initErrorReporting({
  dsn,
  front,
}: TErrorReportingOptions): void {
  if (loading || typeof window === "undefined" || !dsn) {
    return
  }

  loading = import("@sentry/browser")
    .then(({ init }) => {
      init(browserErrorOptions({ dsn, front, release: buildRelease() }))
    })
    .catch(() => undefined)
}
