import { type ErrorComponentProps, useRouter } from "@tanstack/react-router"
import { useCallback, useEffect, useState } from "react"
import { useTranslations } from "@/hooks/use-locale"
import { apiFailure } from "@/lib/api/errors"
import {
  FAILURE_TEXTS,
  type RouteFailureKind,
  routeFailureKind,
} from "@/lib/domain/route-failure"

export interface RouteFailure {
  kind: RouteFailureKind
  title: string
  fix: string
  retryLabel: string
  retrying: boolean
  retry: () => void
}

function isOnline(): boolean {
  return typeof navigator === "undefined" || navigator.onLine !== false
}

export function useRouteFailure({
  error,
  reset,
}: Pick<ErrorComponentProps, "error" | "reset">): RouteFailure {
  const t = useTranslations()
  const router = useRouter()
  const [retrying, setRetrying] = useState(false)
  const kind = routeFailureKind(error, isOnline())
  const said = apiFailure(error)
  const text = FAILURE_TEXTS[kind === "missing" ? "refused" : kind]

  const retry = useCallback(async () => {
    setRetrying(true)

    if (kind === "outdated") {
      window.location.reload()

      return
    }

    try {
      await router.invalidate()
      reset()
    } finally {
      setRetrying(false)
    }
  }, [kind, reset, router])

  useEffect(() => {
    if (kind !== "offline") {
      return
    }

    window.addEventListener("online", retry)

    return () => {
      window.removeEventListener("online", retry)
    }
  }, [kind, retry])

  return {
    kind,
    title: said?.message ?? t(text.title),
    fix: said?.fix ?? t(text.fix),
    retryLabel: t(kind === "outdated" ? "route.reload" : "common.retry"),
    retrying,
    retry,
  }
}
