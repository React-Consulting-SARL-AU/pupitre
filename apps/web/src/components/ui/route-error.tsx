import {
  type ErrorComponentProps,
  Link,
  useRouterState,
} from "@tanstack/react-router"
import { RotateCw, SearchX } from "lucide-react"
import { Button, buttonClassName } from "@/components/ui/button"
import { Callout } from "@/components/ui/callout"
import { EmptyState } from "@/components/ui/empty-state"
import { useTranslations } from "@/hooks/use-locale"
import { useRouteFailure } from "@/hooks/use-route-failure"
import { pageTitle } from "@/lib/domain/page-titles"

export function RouteError({ error, reset }: ErrorComponentProps) {
  const failure = useRouteFailure({ error, reset })

  if (failure.kind === "missing") {
    return <RouteNotFound />
  }

  return (
    <Callout
      action={
        <Button
          icon={RotateCw}
          loading={failure.retrying}
          onClick={failure.retry}
          size="sm"
        >
          {failure.retryLabel}
        </Button>
      }
      fix={failure.fix}
      title={failure.title}
      tone="danger"
    />
  )
}

export function RouteNotFound() {
  const t = useTranslations()
  const list = useRouterState({
    select: (state) =>
      pageTitle(state.matches.at(-1)?.routeId ?? "").parents.at(-1)?.to,
  })

  return (
    <EmptyState
      action={
        <Link
          className={buttonClassName({ variant: "primary" })}
          to={list ?? "/dashboard/servers"}
        >
          {t(list ? "route.backToList" : "nav.backToConsole")}
        </Link>
      }
      description={t("route.notFoundDescription")}
      icon={SearchX}
      title={t("route.notFoundTitle")}
    />
  )
}
