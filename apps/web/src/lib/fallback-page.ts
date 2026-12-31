import { markSvg } from "@pupitre/design/brand"
import { DARK, LIGHT, RADIUS, type ThemeColors } from "@pupitre/design/tokens"
import type { Locale } from "@pupitre/shared/i18n"
import { LEGAL_CONTACTS } from "@pupitre/shared/legal"
import { reportServerError } from "@pupitre/shared/observability/server-errors"
import type { DictionaryKey } from "./i18n/en"
import { translator } from "./i18n/i18n"
import { requestLocale } from "./i18n/locale"

const BAD_REQUEST = 400
const SERVER_ERROR = 500
const REFERENCE_LENGTH = 12

const MACHINE_PATHS = ["/api/", "/_serverFn/"]

interface FallbackText {
  title: DictionaryKey
  description: DictionaryKey
}

const BROKEN: FallbackText = {
  title: "route.failed",
  description: "route.failedFix",
}

const UNREADABLE_ADDRESS: FallbackText = {
  title: "route.notFoundTitle",
  description: "route.unknownAddress",
}

export interface FallbackPageOptions {
  locale: Locale
  reference?: string
  status: number
}

function variables(colors: ThemeColors): string {
  const { base, surface, ink, line, inverse } = colors

  return [
    `--base:${base}`,
    `--surface:${surface}`,
    `--ink:${ink}`,
    `--ink-2:${colors["ink-2"]}`,
    `--ink-3:${colors["ink-3"]}`,
    `--line:${line}`,
    `--inverse:${inverse}`,
    `--inverse-ink:${colors["inverse-ink"]}`,
  ].join(";")
}

const STYLES = `
:root{color-scheme:light dark;${variables(LIGHT)}}
@media (prefers-color-scheme:dark){:root{${variables(DARK)}}}
*{box-sizing:border-box;margin:0}
body{min-height:100dvh;display:grid;place-items:center;padding:24px;background:var(--base);color:var(--ink);font:13px/1.5 system-ui,sans-serif}
main{width:100%;max-width:460px}
.brand{display:flex;align-items:center;gap:10px;margin-bottom:32px;font-size:15px;font-weight:700}
.card{padding:24px;border:1px solid var(--line);border-radius:${RADIUS.md};background:var(--surface)}
.code{margin-bottom:8px;color:var(--ink-3);font:12px ui-monospace,monospace}
h1{font-size:22px;line-height:1.2;letter-spacing:-.01em}
.lead{margin-top:8px;color:var(--ink-2)}
.actions{display:flex;flex-wrap:wrap;gap:8px;margin-top:24px}
.actions a{padding:8px 16px;border:1px solid var(--line);border-radius:${RADIUS.full};color:var(--ink);font-weight:500;text-decoration:none}
.actions .primary{border-color:var(--inverse);background:var(--inverse);color:var(--inverse-ink)}
.help{margin-top:24px;color:var(--ink-3);font-size:12px}
.help a{color:inherit}
a:focus-visible{outline:2px solid var(--ink);outline-offset:2px}
`

// Depends on nothing the application serves: it is what remains when the application cannot render.
export function fallbackPage({
  locale,
  reference,
  status,
}: FallbackPageOptions): string {
  const t = translator(locale)
  const broken = status >= SERVER_ERROR
  const text = broken ? BROKEN : UNREADABLE_ADDRESS
  const code = [status, reference].filter(Boolean).join(" · ")
  const retry = broken
    ? `<a class="primary" href="">${t("common.retry")}</a>`
    : ""

  return `<!doctype html>
<html lang="${locale}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="robots" content="noindex">
<title>${t(text.title)} · ${t("app.name")}</title>
<style>${STYLES}</style>
</head>
<body>
<main>
<div class="brand">${markSvg({ size: 28 })}${t("app.name")}</div>
<div class="card">
<p class="code">${code}</p>
<h1>${t(text.title)}</h1>
<p class="lead">${t(text.description)}</p>
<div class="actions">${retry}<a href="/dashboard">${t("route.openConsole")}</a></div>
</div>
<p class="help">${t("route.help")} <a href="/status">${t("route.helpStatus")}</a> · <a href="mailto:${LEGAL_CONTACTS.support}">${LEGAL_CONTACTS.support}</a></p>
</main>
</body>
</html>`
}

function wantsPage(request: Request): boolean {
  const { pathname } = new URL(request.url)

  return (
    request.method === "GET" &&
    (request.headers.get("accept") ?? "").includes("text/html") &&
    !MACHINE_PATHS.some((prefix) => pathname.startsWith(prefix))
  )
}

function isUnreadable(response: Response): boolean {
  const readable = (response.headers.get("content-type") ?? "").includes(
    "text/html"
  )

  return (
    !readable &&
    (response.status === BAD_REQUEST || response.status >= SERVER_ERROR)
  )
}

function answer(request: Request, status: number, reference?: string) {
  return new Response(
    fallbackPage({ locale: requestLocale(request.headers), reference, status }),
    {
      headers: {
        "cache-control": "no-store",
        "content-type": "text/html; charset=utf-8",
      },
      status,
    }
  )
}

/** Turns a crash, or a bare error a browser would show as a blank page, into a page someone can read. */
export async function withFallbackPage(
  request: Request,
  render: () => Response | Promise<Response>
): Promise<Response> {
  if (!wantsPage(request)) {
    return render()
  }

  try {
    const response = await render()

    return isUnreadable(response) ? answer(request, response.status) : response
  } catch (error) {
    const reference = crypto
      .randomUUID()
      .replaceAll("-", "")
      .slice(0, REFERENCE_LENGTH)

    console.error(`[web] document failed ref=${reference}`, error)
    reportServerError(error, { error_ref: reference, surface: "web" })

    return answer(request, SERVER_ERROR, reference)
  }
}
