import { ERROR_TUNNEL_PATH, handleErrorTunnel } from "./tunnel"

interface TErrorTunnelEnv {
  PUPITRE_ENVIRONMENT?: string
  SENTRY_TUNNEL_DSNS?: string
}

export function isErrorTunnelPath(pathname: string): boolean {
  return pathname === ERROR_TUNNEL_PATH
}

export function serveErrorTunnel(
  request: Request,
  env: TErrorTunnelEnv,
  ctx: { waitUntil: (promise: Promise<unknown>) => void }
): Promise<Response> {
  return handleErrorTunnel(request, {
    allowedDsns: env.SENTRY_TUNNEL_DSNS,
    enabled: env.PUPITRE_ENVIRONMENT === "production",
    waitUntil: (promise) => ctx.waitUntil(promise),
  })
}
