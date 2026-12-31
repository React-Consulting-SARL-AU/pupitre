import { LOCALES } from "@pupitre/shared/i18n"
import {
  DataConsentRequestSchema,
  DataConsentSchema,
  MeSchema,
  ServerForUserSchema,
} from "@pupitre/shared/platform-api/account"
import { t } from "elysia"
import { fromContract } from "../contract-schema"
import { unionEnum } from "../union-enum"

const localeSchema = unionEnum([...LOCALES])

export const meInputBody = t.Object({
  locale: t.Optional(localeSchema),
  organization_id: t.Optional(t.String({ minLength: 1 })),
})

export const meSchema = fromContract(MeSchema, { $id: "Me" })

export const dataConsentBody = fromContract(DataConsentRequestSchema)

export const dataConsentSchema = fromContract(DataConsentSchema, {
  $id: "DataConsent",
})

export const serverForUserSchema = fromContract(ServerForUserSchema, {
  $id: "ServerForUser",
})
