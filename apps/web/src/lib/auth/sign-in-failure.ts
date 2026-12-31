import type { DictionaryKey } from "@/lib/i18n/en"

export const SIGN_IN_PATH = "/auth/sign-in"

export interface SignInFailure {
  title: DictionaryKey
  fix: DictionaryKey
}

const LINK: SignInFailure = {
  title: "auth.failure.link",
  fix: "auth.failure.linkFix",
}

const CANCELLED: SignInFailure = {
  title: "auth.failure.cancelled",
  fix: "auth.failure.cancelledFix",
}

const INTERRUPTED: SignInFailure = {
  title: "auth.failure.interrupted",
  fix: "auth.failure.interruptedFix",
}

const NOT_LINKED: SignInFailure = {
  title: "auth.failure.notLinked",
  fix: "auth.failure.notLinkedFix",
}

const NO_EMAIL: SignInFailure = {
  title: "auth.failure.noEmail",
  fix: "auth.failure.noEmailFix",
}

const CLOSED: SignInFailure = {
  title: "auth.failure.closed",
  fix: "auth.failure.closedFix",
}

const UNKNOWN: SignInFailure = {
  title: "auth.failure.unknown",
  fix: "auth.failure.unknownFix",
}

const FAILURES = new Map<string, SignInFailure>([
  ["invalid_token", LINK],
  ["expired_token", LINK],
  ["attempts_exceeded", LINK],
  ["access_denied", CANCELLED],
  ["state_mismatch", INTERRUPTED],
  ["state_not_found", INTERRUPTED],
  ["please_restart_the_process", INTERRUPTED],
  ["account_not_linked", NOT_LINKED],
  ["email_not_found", NO_EMAIL],
  ["account_deactivated", CLOSED],
  ["banned", CLOSED],
])

// The code comes from the address bar: it only ever picks one of our own sentences.
export function signInFailureOf(code: string): SignInFailure {
  return FAILURES.get(code.toLowerCase()) ?? UNKNOWN
}

export function signInErrorUrl(callbackURL: string): string {
  return `${SIGN_IN_PATH}?${new URLSearchParams({ callbackURL })}`
}
