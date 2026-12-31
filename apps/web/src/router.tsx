import {
  initErrorReporting,
  reportRouteError,
} from "@pupitre/shared/observability/error-reporting"
import { QueryClientProvider } from "@tanstack/react-query"
import { createRouter } from "@tanstack/react-router"
import { DefaultFailure } from "@/components/error/default-failure"
import { RouteNotFound } from "@/components/ui/route-error"
import { readCspNonce } from "@/lib/csp-nonce"
import { createQueryClient } from "@/lib/query/client"
import { routeTree } from "./routeTree.gen"

// Long enough that a cached page never blinks, short enough to show a real wait.
const PENDING_MS = 150

const PENDING_MIN_MS = 300

export function getRouter() {
  if (typeof document !== "undefined") {
    initErrorReporting({ dsn: import.meta.env.VITE_SENTRY_DSN, front: "web" })
  }

  const queryClient = createQueryClient()

  return createRouter({
    context: { queryClient },
    defaultErrorComponent: DefaultFailure,
    defaultNotFoundComponent: RouteNotFound,
    defaultOnCatch: reportRouteError,
    defaultPendingMinMs: PENDING_MIN_MS,
    defaultPendingMs: PENDING_MS,
    defaultPreload: "intent",
    routeTree,
    scrollRestoration: true,
    ssr: { nonce: readCspNonce() },
    Wrap: ({ children }) => (
      <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
    ),
  })
}

declare module "@tanstack/react-router" {
  interface Register {
    router: ReturnType<typeof getRouter>
    server: {
      requestContext: { nonce: string; analyticsToken: string | null }
    }
  }
}
