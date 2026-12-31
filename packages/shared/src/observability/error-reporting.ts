import { browserErrorOptions } from "./browser"
import { buildRelease } from "./build-release"

export type TErrorReportingFront = "site" | "web"

export interface TErrorReportingOptions {
  dsn: string | undefined
  front: TErrorReportingFront
}

let loading: Promise<void> | null = null

// A router boundary swallows what it catches, so the SDK's global handlers never see it.
export function reportRouteError(error: unknown): void {
  loading
    ?.then(() => import("./browser-sdk"))
    .then(({ browserSdk }) => {
      browserSdk.captureException(error)
    })
    .catch(() => undefined)
}

// Only a production build carries a DSN, and the SDK stays out of the entry bundle.
export function initErrorReporting({
  dsn,
  front,
}: TErrorReportingOptions): void {
  if (loading || typeof window === "undefined" || !dsn) {
    return
  }

  loading = import("./browser-sdk")
    .then(({ browserSdk }) => {
      browserSdk.init(
        browserErrorOptions({ dsn, front, release: buildRelease() })
      )
    })
    .catch(() => undefined)
}
