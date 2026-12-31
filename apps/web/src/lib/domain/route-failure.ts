import { ApiError } from "@pupitre/api/client"
import { apiFailure } from "@/lib/api/errors"
import type { DictionaryKey } from "@/lib/i18n/en"

export type RouteFailureKind =
  | "broken"
  | "missing"
  | "offline"
  | "outdated"
  | "refused"
  | "unreachable"

const NOT_FOUND = 404
const SERVER_ERROR = 500

// One wording per browser engine: Chromium, Firefox, Safari, then Vite's own preload failure.
const MISSING_CHUNK_RE =
  /dynamically imported module|Importing a module script failed|Unable to preload CSS/i

const FAILED_FETCH_RE = /failed to fetch|networkerror|load failed/i

function isFailedFetch(error: unknown): boolean {
  if (error instanceof ApiError) {
    return error.status >= SERVER_ERROR && apiFailure(error) === null
  }

  return error instanceof TypeError && FAILED_FETCH_RE.test(error.message)
}

export function routeFailureKind(
  error: unknown,
  online: boolean
): RouteFailureKind {
  if (error instanceof ApiError && error.status === NOT_FOUND) {
    return "missing"
  }

  const outdated =
    error instanceof Error && MISSING_CHUNK_RE.test(error.message)

  if (!online && (outdated || isFailedFetch(error))) {
    return "offline"
  }

  if (outdated) {
    return "outdated"
  }

  if (isFailedFetch(error)) {
    return "unreachable"
  }

  const failure = apiFailure(error)

  return failure && failure.status < SERVER_ERROR ? "refused" : "broken"
}

interface FailureText {
  title: DictionaryKey
  fix: DictionaryKey
}

export const FAILURE_TEXTS: Record<
  Exclude<RouteFailureKind, "missing">,
  FailureText
> = {
  broken: { title: "route.failed", fix: "route.failedFix" },
  offline: { title: "route.offline", fix: "route.offlineFix" },
  outdated: { title: "route.outdated", fix: "route.outdatedFix" },
  refused: { title: "route.refused", fix: "route.refusedFix" },
  unreachable: { title: "route.unreachable", fix: "route.unreachableFix" },
}
