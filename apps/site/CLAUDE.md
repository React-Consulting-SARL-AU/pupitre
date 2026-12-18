# apps/site

`pupitre.studio`, static Astro served by a Cloudflare Worker with static assets, one Worker per environment. `worker/index.ts` only redirects `www` to the apex, answers 404 to a 404 page requested by name and relays the browser's error reports from `POST /api/telemetry/errors` to Sentry. Voice and design: [`PRODUCT.md`](../../docs/product/PRODUCT.md), [`DESIGN.md`](../../docs/product/DESIGN.md).

Banned: component libraries, background animations, illustrations, decorative icons, any hard-coded string outside `src/content`.

## Rules

- Voice: precise, sober, technical without jargon. Forbidden words, checked by test: "AI-powered", "seamless", "blazing", "bank-grade", "secure by design", "revolutionary".
- Screenshots show the real app, through `<ProductShot>` only. None until the app is in the monochrome design: text instead.
- Only two SVGs: a service logo from `@pupitre/design/logos` through `<BrandLogo>`, and an interface icon through `<Icon>`. A test refuses any other `<svg>`.
- The number of free servers comes from `FREE_SERVERS` (`@pupitre/shared/plans`), through `{count}` in `src/content` or an imported `{FREE_SERVERS}` in MDX, never written by hand. The site shows no price (free up to `FREE_SERVERS` servers per organization, a licence granted on request beyond that), no trial, no launch, no billing switch.
- The source code is public (Apache 2.0 + Commons Clause): the site says "source-available" or "source code open to reading", never "open source". The repository address comes from `SOURCE_REPOSITORY_URL` in `src/lib/urls.ts`.
- The site does not sell: the order button opens the console, no account logic here.
- Legal: publisher, signing company, contacts, origins, document register and subprocessors come from `@pupitre/shared/legal`; no page writes a company name by hand. The texts are binding: a `TODO`, `draft: true` or a passage in square brackets fails the production build. What the terms say about the agent (what it sends, what the platform can make it do) is updated before the code that changes it. See [`docs/legal.md`](../../docs/legal.md).
- Anything that would write to the browser or identify a visitor goes into the cookie policy first: Web Analytics writes nothing, so there is no consent banner.

## Architecture notes

- Module pages are generated from `src/content/site/catalog.ts` and `module-docs.ts`: one `docs/services/[module]` route per language, never one MDX file per module. `catalog.ts` follows the categories and order of `MODULE_CATEGORIES` in `@pupitre/shared/catalog`.
- `src/content/changelog/` is the source of the release pipeline's release notes (see [`docs/monorepo.md`](../../docs/monorepo.md#the-changelog)): no Astro collection, no route, no changelog page.
- `PUBLIC_RELEASES_URL` and `PUBLIC_CF_WEB_ANALYTICS_TOKEN` are set by `build:production` and absent locally.
- Fonts in `src/assets/fonts` serve the Open Graph images only; pages use the woff2 files of `@pupitre/design/fonts.css`, never Google Fonts.
- The design lives in `src/styles/global.css` as `@utility` classes on the design tokens: a component never writes a colour, radius or shadow value.

## Tests

Run `bun run test`, never `bun test`, which fails wrongly on Astro components. Content collections do not load in Vitest's Astro container: test pages backed by a collection through their model (frontmatter on disk, `en`/`fr` parity), not their rendering. No Lighthouse runs: performance is measured by hand.
