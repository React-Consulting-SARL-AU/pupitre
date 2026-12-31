import type { ErrorComponentProps } from "@tanstack/react-router"
import { RotateCw } from "lucide-react"
import { ErrorScreen } from "@/components/error/error-screen"
import { NotFoundScreen } from "@/components/error/not-found-screen"
import { Button, buttonClassName } from "@/components/ui/button"
import { useTranslations } from "@/hooks/use-locale"
import { useRouteFailure } from "@/hooks/use-route-failure"

export function FailureScreen({ error, reset }: ErrorComponentProps) {
  const t = useTranslations()
  const failure = useRouteFailure({ error, reset })

  if (failure.kind === "missing") {
    return <NotFoundScreen />
  }

  return (
    <ErrorScreen
      actions={
        <>
          <Button
            icon={RotateCw}
            loading={failure.retrying}
            onClick={failure.retry}
            variant="primary"
          >
            {failure.retryLabel}
          </Button>
          {/* A full load, not a client navigation: the running page is the one that broke. */}
          <a className={buttonClassName()} href="/dashboard">
            {t("route.openConsole")}
          </a>
        </>
      }
      code={failure.kind === "broken" ? "500" : undefined}
      description={failure.fix}
      title={failure.title}
    />
  )
}
