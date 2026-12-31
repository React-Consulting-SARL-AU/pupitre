import { RotateCw } from "lucide-react"
import { Button } from "@/components/ui/button"
import { Callout } from "@/components/ui/callout"
import { RouteNotFound } from "@/components/ui/route-error"
import { useTranslations } from "@/hooks/use-locale"
import { apiFailure } from "@/lib/api/errors"

const NOT_FOUND = 404

export interface AdminFailureProps {
  fetching: boolean
  onRetry: () => void
  error?: unknown
}

export function AdminFailure({ fetching, onRetry, error }: AdminFailureProps) {
  const t = useTranslations()
  const refused = apiFailure(error)

  if (refused?.status === NOT_FOUND) {
    return <RouteNotFound />
  }

  return (
    <Callout
      action={
        <Button icon={RotateCw} loading={fetching} onClick={onRetry} size="sm">
          {t("common.retry")}
        </Button>
      }
      fix={refused?.fix ?? t("common.retryLater")}
      title={refused?.message ?? t("admin.failed")}
      tone="danger"
    />
  )
}
