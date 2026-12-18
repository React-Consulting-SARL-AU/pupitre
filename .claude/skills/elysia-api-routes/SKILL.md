---
name: elysia-api-routes
description: Write or modify an Elysia route of `/api/v1` in `packages/api/src/lib/api/routes` — flat router or folder, colocated `t` schemas, guards `authPlugin`, `requireAuth`, `requireOrg`, `requireRole`, `requireLicense`, `requireServer`, `requirePlatformAdmin`, `serializeData`, `withOrganization`, `{ error: { code, message, fix? } }` errors, registration in `routes/index.ts`, admin routes hidden by `hiddenRoutes`, integration test on the SQLite harness. Use whenever an API endpoint is added, moved or touched.
---

# Elysia routes — `/api/v1`

`packages/api` is the single contract for the console (`apps/web`), the desktop app and the agent, consumed through Eden Treaty (`@pupitre/api/client`): a badly typed route breaks all three. A route absent from `docs/contracts/platform-api.md` does not exist; the contract is amended first.

Paths under `packages/api/src/`.

| File | Role |
| --- | --- |
| `server.ts` | `createApi(routes)` mounted on `/api/v1`: openapi (`/api/v1/openapi`, json at `/openapi/json`), error handling, rate limiting, `configureApi({ prisma, auth })` |
| `lib/api/routes/index.ts` | mounts `authPlugin` then each router; `hiddenRoutes(router)` for the admin group |
| `lib/api/routes/<resource>.ts` · `<resource>-schemas.ts` | a router and its colocated `t` schemas; a folder (`servers/`) when the domain has several sub-routers |
| `lib/api/plugins/{auth,guards}.ts` | `authPlugin`, `resolveAuthContext`; the guards, `hasPermission`, `ROLE_RANK` |
| `lib/api/prisma.ts` | `getPrisma`, `ApiPrisma`, `serializeData`, `withOrganization` |
| `lib/api/{errors,openapi-models,validation-errors,rate-limit}.ts` | `apiError`, `createErrorRef`; `errorResponse`, `withAuthErrors`, `dataResponse`, `paginatedResponse`, `dateTime`; `GLOBAL_RATE_LIMIT` |
| `lib/i18n/index.ts` | `resolveLocale(headers)`, `translate(locale, key, params)`, fr/en dictionary |
| `lib/<domain>/` | the business logic (`me/`, `servers/`, `devices/`, `billing/`, `releases/`…) |
| `testing/` · `__tests__/api/` | the SQLite harness; route integration tests |
| `packages/shared/src/api/errors.ts` | `API_ERROR_CODES`, `ApiErrorBodySchema` |
| `packages/shared/src/permissions/` | roles `owner`, `admin`, `member` and `<scope>:<action>` slugs |

## Rules

- The router only wires: HTTP → domain function in `lib/<domain>/` → `serializeData`. No Prisma call and no business rule in a router. The domain reads the client through `getPrisma()`, never by instantiating it.
- Error codes come from `@pupitre/shared/api/errors`; a new code is declared there (`apiError` refuses an unknown one at compile time). Messages are translated: fr and en keys in `lib/i18n/index.ts`, `translate(resolveLocale(request.headers), key)` in the handler.
- Types are inferred (Prisma for entities, `t` for inputs and outputs, Eden on the client), never redeclared.
- Imports in `packages/api` are relative (no `@/` alias). `@pupitre/api/lib/*` is forbidden outside the package (`scripts/assert-package-boundaries.ts`). The Prisma client comes from `@pupitre/db/cloudflare/client` (`ApiPrisma`), never `@pupitre/db/client` outside tests. No `export … from` (Biome `noBarrelFile`).
- Stripe: a route never creates a licence or a seat at the end of a checkout; webhooks are the only entry. The one exception is the `granted` licence from `/admin` (`lib/billing/admin.ts`). Under `BILLING_MODE=off` (production) checkout, portal, seats and webhook refuse with 409 `conflict` (`BillingOffError`, `assertBillingOn` in `lib/billing/runtime.ts`) and nothing calls Stripe. Nothing else writes `Subscription` outside the webhook, and a Stripe subscription only stops through the provider's `cancelSubscription`, never through a row.
- Contract field names are `snake_case` (`public_key`, `enrollment_token`): the `t` schema takes them as they are, the domain function translates to the Prisma model.
- A router carries a `name`, its `tags` and, if needed, a `prefix`; sub-routers of a folder have neither prefix nor tags. A single-route router (`me`) writes the whole path, so the openapi lists `/api/v1/me` and not `/api/v1/me/`.

## Guards

Mounted once, right after `new Elysia(...)`. Each resolves the session itself through `resolveAuthContext(request)` (memoized per request), so none depends on mount order or on `authPlugin`; Elysia deduplicates a named plugin mounted several times.

| Guard | Injects | Refuses | For |
| --- | --- | --- | --- |
| `authPlugin` | `user`, `session`, `organizationId`, `role`, `platformRole` (role in the Pupitre organization, `PLATFORM_ORGANIZATION_ID`), `isPlatformAdmin`; all nullable except the last | nothing: the anonymous passes with `user: null` | mounted first in `routes/index.ts`; routes with an optional session |
| `requireAuth` | `user`, `session` non-null | 401 `unauthenticated` | `/me`, `/me/devices` |
| `requireOrg` | also `organizationId` and `role` non-null (role from the `member` table) | 401; 403 `forbidden` (with `fix`) without an active organization or if no longer a member | `/servers`, `/orgs/:id/*` |
| `requireRole("admin")` | as `requireOrg` | 403 `forbidden` below the requested role; `owner` > `admin` > `member` (`ROLE_RANK`) | `/servers/:id/assign`, invitations, billing as `owner` |
| `requireLicense` | as `requireOrg` | 403 `license_required` beyond the free servers without a live licence; 403 `server_suspended` when the team holds the organization suspended or closed; `fix` towards support | everything that presupposes a usable licence: `POST /servers/enroll`, assignment |
| `requireServer` | `currentServer`: the `Server` whose `serverTokenHash` is the SHA-256 of the bearer, any status except `revoked` | 401 `unauthenticated` without bearer, unknown token, or `revoked` (with `fix`) | `/agent/state`, `/agent/heartbeat`, `/agent/release/:version` |
| `requirePlatformAdmin` | `platformRole` non-null: any member of the Pupitre organization | 401; 403 `platform_admin_required` | reading under `/admin/**` |
| `requirePlatformRole("admin")` | `platformRole` is `admin` or `owner` | 403 `platform_role_required` | acting under `/admin/**` (suspend, ban, answer a mail); an `/admin` router is split into a read and a write instance |
| `requirePublisher` | `actor`: `{ userId, source: "console" }` for an `admin`/`owner` session of the Pupitre organization, `PIPELINE_ACTOR` for the `PUPITRE_PUBLISH_TOKEN` token | 401 `publish_token_invalid`; 403 like `requirePlatformRole("admin")` | publishing and promoting a version |

- It is `currentServer` and not `server` because Elysia reserves `server` (the Bun instance). A `suspended` server passes `requireServer`: `/agent/state` tells it `license: "suspended"` (and `entitlement`, the same, for agents from before 2.0.0). Server tokens are prefixed `pupitre_srv_` (`lib/servers/tokens.ts`), and `authPlugin` does not look for a Better Auth session behind such a bearer.
- `POST /agent/exchange` and `POST /webhooks/stripe` have no session guard: they verify the enrolment token and the Stripe signature in their domains.
- Fine-grained permissions finer than the role: the handler calls `hasPermission(role, "servers:assign")` and refuses with 403 `forbidden`.

## Errors

One shape: `{ error: { code, message, fix? } }`; `message` is in the request's language (`Accept-Language`, French by default), `fix` states the remedy and the app shows it as is.

```ts
try {
  return { data: serializeData(await addDevice(user.id, body)) }
} catch (error) {
  if (error instanceof PublicKeyNotEd25519Error) {
    set.status = 422
    return apiError(
      "key_not_ed25519",
      translate(locale, "key_not_ed25519"),
      translate(locale, "key_not_ed25519_fix")
    )
  }

  throw error
}
```

A known domain error maps to a status; the rest bubbles up. Declare every returned status in `response` (`errorResponse` for errors, `withAuthErrors({ 200: … })` adds 401 and 403). `server.ts` handles on its own: `t` validation (422 `validation`, message with the field's path, `fix` with the reason), unreadable body (400 `validation`), unknown route (404 `not_found`), exception (500 `internal` with a logged reference, never the cause or stack), rate overflow (429 `rate_limited`, `retry-after`, 300 requests per minute per `cf-connecting-ip`, in memory).

## `serializeData` and `withOrganization`

- Every value from Prisma goes through `serializeData` before leaving (`Date` → ISO string, `BigInt` and `Decimal` → string, `null` kept); response schemas declare dates as `dateTime`. A list or a single item leaves wrapped in `{ data }` (`dataResponse`, `paginatedResponse`).
- A domain function that reads or writes an organization's tables (`Member`, `Invitation`, `Server`, `Subscription`, `OrganizationBilling`, `Event`) goes through `withOrganization(getPrisma(), organizationId)`: every `where` and `create` receives `organizationId`, and a query pointing at another organization throws `OrganizationScopeViolationError`. Tables without `organizationId` (`User`, `Device`, `Release`…) are not touched. Filters nested in `OR` or `AND` are not inspected: no `organizationId` goes in them.

## Registration

`routes/index.ts` mounts `authPlugin` first, then each router, then the hidden admin group. `.use(devicesRoutes)` joins the chain; an admin router goes inside `hiddenRoutes(new Elysia({ name: "admin-routes", prefix: "/admin" }).use(...))`, and `requirePlatformAdmin` goes on each admin router. The app is built with `aot: false` because Cloudflare Workers forbids `new Function`; in that mode an unreadable JSON body bubbles up as a `SyntaxError` rather than the `PARSE` code, and `onError` handles both.

## Example: `routes/devices.ts`

```ts
export const devicesRoutes = new Elysia({
  name: "devices-routes",
  prefix: "/me/devices",
  tags: ["Devices"],
})
  .use(requireAuth)
  .get(
    "/",
    async ({ user }) => ({ data: serializeData(await listDevices(user.id)) }),
    {
      detail: { summary: "The user's devices" },
      response: { 200: t.Object({ data: t.Array(deviceSchema) }), 401: errorResponse },
    }
  )
  .delete(
    "/:id",
    async ({ user, params, request, set }) => {
      if (!(await removeDevice(user.id, params.id))) {
        set.status = 404
        return apiError("not_found", translate(resolveLocale(request.headers), "device_not_found"))
      }

      set.status = 204
    },
    {
      params: t.Object({ id: t.String() }),
      response: { 204: t.Void(), 401: errorResponse, 404: errorResponse },
    }
  )
```

The schemas live in `device-schemas.ts` (a response schema carries an `$id`, e.g. `{ $id: "Device" }`, to be reused in the OpenAPI), the domain in `lib/devices/devices.ts`.

## Integration test

The harness (`@pupitre/api/testing`) starts the same app on a SQLite built from D1's migrations (`boot.test.ts` requires less than three seconds). `bootApiTestServer` once per file, `resetDb` before each test, `createUser` and `createSession({ userId })` (personal organization active by default, `activeOrganizationId: null` for a bare session), `apiRequest(path, { method, body, session, bearer, headers, locale })`, `createOrganizationWithMembers({ roles })`, `createServer({ organizationId, status })` (returns the plain token). Tests come before the code and cover the expected behaviour, the no-session case, and another user's or organization's resource not being visible. `__tests__/api/devices.test.ts` is the model.

A mechanism test (guard, error, openapi) builds its own app with `createApi(routes)` and `api.handle(new Request(...))` (`guards.test.ts`, `errors.test.ts`). The Eden client is tested with `createApiClient(TEST_BASE_URL, { fetch: server.fetch, headers })` and `unwrap(...)`, which throws shared's `ApiError`. `*.test.ts` and `testing/**` have their own Biome overrides (`useAwait` and `noVoid` off).

Run `bun --cwd=packages/api run lint`, `check:types`, `test`.
