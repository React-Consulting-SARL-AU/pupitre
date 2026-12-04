export const SERVER_ERROR_TAG_KEYS: ReadonlySet<string> = new Set([
  "elysia_code",
  "event",
  "health_status",
  "job_name",
  "marker",
  "method",
  "module",
  "provider",
  "service",
  "source",
  "surface",
])

export const SERVER_ERROR_CONTEXT_KEYS: ReadonlySet<string> = new Set([
  "attempt",
  "bucket",
  "cron",
  "pathname",
  "reason",
  "route",
  "started_at",
  "status",
])

export const CLIENT_ERROR_TAG_KEYS: ReadonlySet<string> = new Set([
  "front",
  "surface",
])

export const CLIENT_ERROR_CONTEXT_KEYS: ReadonlySet<string> = new Set([
  "pathname",
  "status",
  "surface",
])

export function withKeys(
  base: ReadonlySet<string>,
  extra: Iterable<string> = []
): ReadonlySet<string> {
  return new Set([...base, ...extra])
}
