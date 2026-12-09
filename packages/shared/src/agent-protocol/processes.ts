import { z } from "zod"
import { ProjectNameSchema, SessionSchema } from "./state"

export const AGENT_KINDS = [
  "claude",
  "codex",
  "cursor",
  "gemini",
  "copilot",
  "opencode",
  "hermes",
] as const

const AgentKindSchema = z.enum(AGENT_KINDS)

export type AgentKind = z.infer<typeof AgentKindSchema>

export const AgentOpenParamsSchema = z.strictObject({
  kind: AgentKindSchema,
  project: ProjectNameSchema,
})

export const AgentOpenResultSchema = z.object({
  command: z.string(),
  session: z.string(),
})

export const PAIRING_KINDS = ["t3code"] as const

// Shown in the agent's list of paired devices; never starts with a dash, so the CLI cannot read it as a flag.
export const PAIRING_LABEL_PATTERN = /^[A-Za-z0-9][A-Za-z0-9 ._-]{0,63}$/

export const AgentPairParamsSchema = z.strictObject({
  kind: z.enum(PAIRING_KINDS),
  label: z.string().regex(PAIRING_LABEL_PATTERN),
})

// `url` carries a one-time token and is reachable only on the server's loopback.
export const AgentPairResultSchema = z.object({
  url: z.string(),
  expires_at: z.string(),
})

export const SessionsListResultSchema = z.object({
  sessions: z.array(SessionSchema),
})

export const SessionsCleanResultSchema = z.object({
  killed: z.int().nonnegative(),
})

export const ProcessSchema = z.object({
  pid: z.int().positive(),
  cpu: z.number().nonnegative(),
  ram_mb: z.int().nonnegative(),
  command: z.string(),
  project: z.string(),
})

export type Process = z.infer<typeof ProcessSchema>

export const ProcessesListResultSchema = z.object({
  processes: z.array(ProcessSchema),
})

export type ProcessesListResult = z.infer<typeof ProcessesListResultSchema>

export const ProcessKillParamsSchema = z.strictObject({
  pid: z.int().positive(),
  force: z.boolean().optional(),
})
