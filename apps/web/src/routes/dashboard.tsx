import type { OrgRole } from "@pupitre/shared/permissions"
import { useQuery } from "@tanstack/react-query"
import {
  createFileRoute,
  Outlet,
  redirect,
  useRouterState,
} from "@tanstack/react-router"
import { SignInRedirect } from "@/components/auth/sign-in-redirect"
import { DashboardShell } from "@/components/dashboard/dashboard-shell"
import { FailureScreen } from "@/components/error/failure-screen"
import { LoadingState } from "@/components/ui/loading-state"
import { RouteNotFound } from "@/components/ui/route-error"
import { useTranslations } from "@/hooks/use-locale"
import { isUnauthenticated } from "@/lib/api/errors"
import { meQueryOptions } from "@/lib/api/queries"
import {
  consentAndComeBack,
  readSessionOrSignIn,
} from "@/lib/auth/session-gate"
import { consoleSection } from "@/lib/domain/chrome"
import { sendsToConsent } from "@/lib/domain/consent-gate"
import { LICENSE_ROUTE, sendsToLicense } from "@/lib/domain/license-gate"

export const Route = createFileRoute("/dashboard")({
  // The console reads the session in the browser, so the gate does too.
  ssr: false,
  beforeLoad: async ({ context, location }) => {
    const me = await readSessionOrSignIn({ context, location })

    if (!me) {
      return
    }

    if (
      sendsToConsent({
        consent: me.data_consent,
        pathname: location.pathname,
      })
    ) {
      throw consentAndComeBack(location.href)
    }

    if (sendsToLicense({ license: me.license, pathname: location.pathname })) {
      throw redirect({ to: LICENSE_ROUTE })
    }
  },
  component: DashboardLayout,
  errorComponent: FailureScreen,
  notFoundComponent: RouteNotFound,
})

function DashboardLayout() {
  const t = useTranslations()
  const me = useQuery(meQueryOptions())
  const { href, pathname } = useRouterState({
    select: (state) => state.location,
  })

  if (me.isPending) {
    return (
      <div className="flex flex-1 items-center justify-center bg-base">
        <LoadingState label={t("nav.opening")} />
      </div>
    )
  }

  if (me.isError && isUnauthenticated(me.error)) {
    return <SignInRedirect href={href} />
  }

  if (!me.data) {
    return (
      <FailureScreen
        error={me.error}
        reset={() => {
          me.refetch()
        }}
      />
    )
  }

  return (
    <DashboardShell
      value={{
        user: me.data.user,
        organizations: me.data.organizations,
        activeOrganization: me.data.active_organization,
        role: me.data.role as OrgRole | null,
        license: me.data.license,
        platformRole: me.data.platform_role as OrgRole | null,
        platformCanAct: me.data.platform_can_act,
      }}
    >
      <div className="animate-enter" key={consoleSection(pathname)}>
        <Outlet />
      </div>
    </DashboardShell>
  )
}
