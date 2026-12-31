import { useNavigate } from "@tanstack/react-router"
import { useEffect, useState } from "react"

interface SignInRedirectProps {
  href: string
}

export function SignInRedirect({ href }: SignInRedirectProps) {
  const navigate = useNavigate()
  // The address changes while the redirect runs: following it would nest the callback in itself, endlessly.
  const [callbackURL] = useState(href)

  useEffect(() => {
    navigate({ replace: true, search: { callbackURL }, to: "/auth/sign-in" })
  }, [callbackURL, navigate])

  return null
}
