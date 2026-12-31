import {
  Link,
  useCanGoBack,
  useRouter,
  useRouterState,
} from "@tanstack/react-router"
import { ArrowLeft } from "lucide-react"
import { ErrorScreen } from "@/components/error/error-screen"
import { Button, buttonClassName } from "@/components/ui/button"
import { useTranslations } from "@/hooks/use-locale"

export function NotFoundScreen() {
  const t = useTranslations()
  const router = useRouter()
  const canGoBack = useCanGoBack()
  const pathname = useRouterState({
    select: (state) => state.location.pathname,
  })

  return (
    <ErrorScreen
      actions={
        <>
          <Link
            className={buttonClassName({ variant: "primary" })}
            to="/dashboard"
          >
            {t("route.openConsole")}
          </Link>
          {canGoBack ? (
            <Button
              icon={ArrowLeft}
              onClick={() => {
                router.history.back()
              }}
            >
              {t("route.previousPage")}
            </Button>
          ) : null}
        </>
      }
      code="404"
      description={t("route.unknownAddress")}
      title={t("route.notFoundTitle")}
    >
      <p className="mt-4 break-all rounded-sm bg-sunken px-3 py-2 font-data text-[12px] text-ink-2">
        {pathname}
      </p>
    </ErrorScreen>
  )
}
