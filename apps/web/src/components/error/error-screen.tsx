import { LEGAL_CONTACTS } from "@pupitre/shared/legal"
import type { ReactNode } from "react"
import { ConsoleBrand } from "@/components/dashboard/console-brand"
import { useTranslations } from "@/hooks/use-locale"

export interface ErrorScreenProps {
  code?: string
  title: string
  description: string
  actions: ReactNode
  children?: ReactNode
}

const HELP_LINK =
  "underline underline-offset-2 hover:text-ink focus-visible:outline-2 focus-visible:outline-ink focus-visible:outline-offset-2"

export function ErrorScreen({
  code,
  title,
  description,
  actions,
  children,
}: ErrorScreenProps) {
  const t = useTranslations()

  return (
    <main className="flex flex-1 items-center justify-center bg-base px-6 py-12">
      <div className="w-full max-w-[460px]">
        <div className="mb-8">
          <ConsoleBrand />
        </div>

        <div className="rounded-md bg-surface p-6 shadow-raised" role="alert">
          {code ? (
            <p className="mb-2 font-data text-[12px] text-ink-3 tabular-nums">
              {code}
            </p>
          ) : null}
          <h1 className="font-bold font-display text-[22px] text-ink leading-[1.2] tracking-[-0.01em]">
            {title}
          </h1>
          <p className="mt-2 text-[13px] text-ink-2">{description}</p>
          {children}
          <div className="mt-6 flex flex-wrap gap-2">{actions}</div>
        </div>

        <p className="mt-6 text-[12px] text-ink-3">
          {t("route.help")}{" "}
          <a className={HELP_LINK} href="/status">
            {t("route.helpStatus")}
          </a>
          {" · "}
          <a className={HELP_LINK} href={`mailto:${LEGAL_CONTACTS.support}`}>
            {LEGAL_CONTACTS.support}
          </a>
        </p>
      </div>
    </main>
  )
}
