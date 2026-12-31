import { captureException, init } from "@sentry/browser"

// Behind a dynamic import, the bundler keeps a package whole: naming what is used here drops the rest of the SDK.
export const browserSdk = { captureException, init }
