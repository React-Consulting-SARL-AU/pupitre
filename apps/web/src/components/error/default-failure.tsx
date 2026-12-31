import {
  type ErrorComponentProps,
  useRouterState,
} from "@tanstack/react-router"
import { FailureScreen } from "@/components/error/failure-screen"
import { RouteError } from "@/components/ui/route-error"
import { sidebarCarriesChrome } from "@/lib/domain/chrome"

export function DefaultFailure(props: ErrorComponentProps) {
  const insideConsole = useRouterState({
    select: (state) => sidebarCarriesChrome(state.location.pathname),
  })

  return insideConsole ? (
    <RouteError {...props} />
  ) : (
    <FailureScreen {...props} />
  )
}
