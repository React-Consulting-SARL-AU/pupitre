import { fileURLToPath } from "node:url"
import mdx from "@astrojs/mdx"
import sitemap from "@astrojs/sitemap"
import { PUPITRE_ORIGINS } from "@pupitre/shared/legal"
import tailwindcss from "@tailwindcss/vite"
import { defineConfig, envField } from "astro/config"
import { resolveBuildCommitSha } from "../../scripts/build-commit-sha"
import { readDeployedPublicEnv } from "../../scripts/deployed-public-env"
import { legalGuard } from "./scripts/legal"
import { notFoundPages } from "./scripts/not-found"

const deployedPublicEnv = process.argv.includes("build")
  ? readDeployedPublicEnv(
      fileURLToPath(new URL(".", import.meta.url)),
      "PUBLIC_SENTRY_"
    )
  : {}

export default defineConfig({
  site: PUPITRE_ORIGINS.site,
  output: "static",
  trailingSlash: "always",
  // The default strips the space between two inline elements, as JSX does: words would run together.
  compressHTML: true,
  env: {
    schema: {
      PUBLIC_SENTRY_DSN: envField.string({
        context: "client",
        access: "public",
        optional: true,
        default: deployedPublicEnv.PUBLIC_SENTRY_DSN,
      }),
    },
  },
  i18n: {
    defaultLocale: "en",
    locales: ["en", "fr"],
  },
  integrations: [
    legalGuard(),
    mdx(),
    sitemap({
      i18n: { defaultLocale: "en", locales: { en: "en", fr: "fr" } },
      filter: (page) => !page.includes("/404"),
    }),
    notFoundPages(),
  ],
  markdown: {
    syntaxHighlight: false,
  },
  vite: {
    plugins: [tailwindcss()],
    build: {
      sourcemap: "hidden",
      cssTarget: [
        "chrome111",
        "edge111",
        "firefox114",
        "safari16.4",
        "ios16.4",
      ],
    },
    define: {
      __RC_BUILD_SHA__: JSON.stringify(resolveBuildCommitSha()),
    },
  },
})
