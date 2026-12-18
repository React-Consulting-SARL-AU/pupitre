# apps/web

The platform: console, API and authentication. API contract: [`docs/contracts/platform-api.md`](../../docs/contracts/platform-api.md).

## Choices

- UI: Base UI + shadcn/ui on `@pupitre/design`; `render` prop, never `asChild`; never Radix. Icons: Lucide only.
- Forms: React Hook Form + Zod via `@/hooks/use-form`. Server state: native TanStack Query.
- Stripe Managed Payments through Checkout and Payment Links only, dormant while `BILLING_MODE=off` (production): checkout and portal are refused, nothing calls Stripe, and a licence beyond the free servers only comes from an admin grant (`granted`). The Stripe code (Checkout, portal, `POST /orgs/:id/seats`) stays in place for `BILLING_MODE=stripe`.
- Licence: free up to `FREE_SERVERS` servers per organization; beyond that, a licence (live `Subscription`, `granted` or Stripe product) adds its seats. The console says "licence", never "subscription", "plan" or "trial".
- Banned: `axios`, `react-query`, `@tanstack/react-table`, `express`, `@polar-sh/*`, Stripe Elements.

## Rules

- The console has no business logic: it calls the API the way the desktop app does. A business rule lives in `packages/api/src/lib/`, never in a route or a component.
- Multi-tenancy: `useDashboardContext()` for `{ user, activeOrganization, role }`, `usePermission(slug)` with slugs from `@pupitre/shared/permissions`. API guards: `requireOrg`, `requireRole`, `requireServer`, `requirePlatformAdmin`.
- Webhooks are the only entry of Stripe billing: the console creates nothing at the end of a checkout, it waits for the event. Idempotence by `event.id`.
- The platform does not know the content of a server: no route receives a project, a secret or a customer file. A PR that adds such a field is refused.
- Admin routes sit under `/admin/**` with `{ detail: { hide: true } }` on the Elysia side.
- Files are `{feature}-{context}-{type}.tsx`, no barrel files. Types are inferred from Prisma and Eden, never redeclared. Zod in `src/lib/schemas/`.
- Use the primitive, not the hand-written version: direct `useForm` → `@/hooks/use-form` · loading/error `useState` → `useRequestCycle` · empty block → `<EmptyState>` · page title → `<PageHeader>` · table with a manual query → `<AsyncDataTable>` · confirmation dialog → `<ConfirmFormDialog>` · tabs → `<PageTabs>` · irreversible action → `<DangerZone>` · row buttons → `<RowActionsMenu>` · filter in `useState` → `useListSearch(Route)`.
- Every page under `/dashboard/**` and `/admin/**` has an entry in `src/lib/domain/page-titles.ts`.
- i18n: fr and en in the same pass, sentences in `src/lib/i18n/strings/<domain>.ts` (`{ en, fr }`). Outside React, a domain module returns a key (`DictionaryKey`), never a sentence. The language comes from the `pupitre_locale` cookie, then `Accept-Language`.
- Theme, language and legal pages are reachable everywhere, including on authentication: the root route's footer outside the console, the sidebar's account menu under `/dashboard/**` (`sidebarCarriesChrome`).

## Tests

`test:e2e` serves everything from one local origin, `localhost:3000`: `e2e/harness/server.ts` answers `/api/v1` and `/api/auth` from the SQLite harness and proxies the rest to Vite. When another dev server holds the port, `PUPITRE_E2E_PORT=3300 bun run test:e2e` moves the harness and Vite (port + 100) together.
