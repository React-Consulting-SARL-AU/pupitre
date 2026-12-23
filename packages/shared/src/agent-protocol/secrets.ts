import { z } from "zod"
import { RequestIdSchema } from "./envelope"
import { ProjectEnvResultSchema } from "./projects"
import { ProcessIdSchema, ProjectNameSchema } from "./state"

const SecretKeySchema = z.string().regex(/^[A-Z][A-Z0-9_]*$/)

export const ServiceSecretParamsSchema = z.strictObject({
  id: z.string().min(1),
  key: SecretKeySchema,
})

export const ServiceSecretResultSchema = z.object({
  key: SecretKeySchema,
})

export const SecretEventSchema = z.object({
  id: RequestIdSchema,
  event: z.literal("secret"),
  key: SecretKeySchema,
  value: z.string(),
})

export type SecretEvent = z.infer<typeof SecretEventSchema>

export const SecretsSyncParamsSchema = z.strictObject({
  project: ProjectNameSchema,
  process: ProcessIdSchema.optional(),
})

export const SecretsSyncResultSchema = ProjectEnvResultSchema

export const DB_ENGINES = ["mysql", "postgres", "mongodb"] as const

const DbEngineSchema = z.enum(DB_ENGINES)

export type DbEngine = z.infer<typeof DbEngineSchema>

export const DbParamsSchema = z.strictObject({
  engine: DbEngineSchema,
  name: z.string().min(1).optional(),
})

export const DbImportParamsSchema = DbParamsSchema.extend({
  // The database one dump is loaded into, replacing what it holds; name is then the dump's file name, since an export's carries its hour.
  // Sent only to an agent that answers db.list, the others refuse it.
  into: z.string().min(1).optional(),
}).refine(({ name, into }) => into === undefined || name !== undefined, {
  message: "into loads the one file that name gives",
  path: ["into"],
})

export const DbListParamsSchema = z.strictObject({ engine: DbEngineSchema })

const DatabaseSchema = z.object({
  name: z.string(),
  // Absent when the engine does not say.
  size_bytes: z.int().nonnegative().optional(),
  // Tables, or collections.
  tables: z.int().nonnegative().optional(),
})

export type Database = z.infer<typeof DatabaseSchema>

// The engine's own databases are left out: they are neither exported nor dropped.
export const DbListResultSchema = z.object({
  databases: z.array(DatabaseSchema),
})

export type DbListResult = z.infer<typeof DbListResultSchema>

export const DbDropParamsSchema = z.strictObject({
  engine: DbEngineSchema,
  name: z.string().min(1),
})

export const DbDropResultSchema = z.object({ dropped: z.string() })

export type DbDropResult = z.infer<typeof DbDropResultSchema>

export const DbDumpResultSchema = z.object({
  path: z.string(),
  size_bytes: z.int().nonnegative(),
})

export type DbDumpResult = z.infer<typeof DbDumpResultSchema>

export const DbImportResultSchema = z.object({
  imported: z.array(z.string()),
})

export type DbImportResult = z.infer<typeof DbImportResultSchema>

export const DbShellResultSchema = z.object({
  command: z.string(),
})

export const DbUrlResultSchema = z.object({
  url: z.string(),
})

// Under the minute Codex grants a tool call, so the model reads a timeout rather than a dropped call.
export const DB_QUERY = {
  timeout_ms: 45_000,
  output_max_bytes: 64_000,
  query_max_length: 100_000,
} as const

// Redis answers queries only: it has no dump, shell or address of its own in the protocol.
export const DB_QUERY_ENGINES = [...DB_ENGINES, "redis"] as const

export const DbQueryParamsSchema = DbParamsSchema.extend({
  engine: z.enum(DB_QUERY_ENGINES),
  query: z.string().min(1).max(DB_QUERY.query_max_length),
})

export const DbQueryResultSchema = z.object({
  output: z.string(),
  truncated: z.boolean(),
  failed: z.boolean(),
})

export type DbQueryResult = z.infer<typeof DbQueryResultSchema>

const TUNNEL_STATES = ["running", "stopped", "failed", "absent"] as const

const TunnelStateSchema = z.enum(TUNNEL_STATES)

export type TunnelState = z.infer<typeof TunnelStateSchema>

export const TunnelRouteSchema = z.object({
  hostname: z.string(),
  service: z.string(),
  project: z.string().optional(),
  // Absent from an agent that has no access gate.
  protected: z.boolean().optional(),
})

export type TunnelRoute = z.infer<typeof TunnelRouteSchema>

const EXPOSURE_PROVIDERS = ["cloudflare", "caddy"] as const

const ExposureProviderSchema = z.enum(EXPOSURE_PROVIDERS)

export const TunnelStatusResultSchema = z.object({
  // Null when no exposure module holds the machine.
  provider: ExposureProviderSchema.nullable(),
  installed: z.boolean(),
  state: TunnelStateSchema,
  routes: z.array(TunnelRouteSchema),
})

export type TunnelStatusResult = z.infer<typeof TunnelStatusResultSchema>
