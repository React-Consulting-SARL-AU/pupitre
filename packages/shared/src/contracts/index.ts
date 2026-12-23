import { z } from "zod"
import {
  COMMAND_NAMES,
  COMMANDS,
  LIMITED_COMMANDS,
  MIGRATION_COMMANDS,
  RESTRICTED_COMMANDS,
  UNENROLLED_COMMANDS,
} from "../agent-protocol"
import { BackupSecretsSchema } from "../agent-protocol/backup"
import {
  EventSchema,
  LogEventSchema,
  PROTOCOL_VERSION,
  RequestSchema,
  ResponseSchema,
  StepEventSchema,
} from "../agent-protocol/envelope"
import {
  ProtocolErrorCodeSchema,
  ProtocolErrorSchema,
} from "../agent-protocol/errors"
import { FileEventSchema } from "../agent-protocol/files"
import {
  HardenSudoSecretsSchema,
  InstallSecretsSchema,
} from "../agent-protocol/install"
import { ConfigRevisionSchema } from "../agent-protocol/migrate"
import { DB_QUERY, SecretEventSchema } from "../agent-protocol/secrets"
import {
  NAME_AFFIX_MAX,
  NAME_AFFIX_PATTERN,
  PORT_SPAN_CAPABILITY,
  PORT_SPAN_DEFAULT,
  PORT_SPAN_MAX,
  PROJECT_BARE_CAPABILITY,
  PROJECT_DIR_CAPABILITY,
  PROJECT_DIR_MAX,
  PROJECT_DIR_PATTERN,
  PROJECT_NAMING_CAPABILITY,
  PROJECT_REPO_CAPABILITY,
  ProjectSchema,
} from "../agent-protocol/state"
import { EnrollSecretsSchema } from "../agent-protocol/system"
import { FOLLOW_LIMIT_MS } from "../agent-protocol/timeouts"
import {
  BACKUP_BUCKET_PATTERN,
  BACKUP_CONTAINER,
  BACKUP_DATABASE_ITEM_PATTERN,
  BACKUP_ENDPOINT_PATTERN,
  BACKUP_EXCLUDED_DIRS,
  BACKUP_EXTRA_PATH_PATTERN,
  BACKUP_FORMAT,
  BACKUP_HOME_EXCLUDED,
  BACKUP_HOME_PATHS,
  BACKUP_ID_PATTERN,
  BACKUP_KDF,
  BACKUP_NAME_MAX,
  BACKUP_NAME_PATTERN,
  BACKUP_PROJECT_ITEM_PATTERN,
  BACKUP_REGION_PATTERN,
  BackupBeatSchema,
  BackupDeclarationSchema,
  BackupLocationSchema,
  BackupManifestSchema,
  BackupPartKeySchema,
  BackupPartSchema,
} from "../backup"
import {
  FieldSchema,
  INFISICAL_CLIENT_ID_MAX,
  INFISICAL_CLIENT_ID_PATTERN,
  INFISICAL_DEFAULT_DOMAIN,
  MANDATORY_MODULE_IDS,
  ManifestSchema,
  MODULE_IDS,
  PRESETS,
  PresetSchema,
  RUNTIME_TOOLS,
} from "../catalog"
import { FORMAT_PATTERNS } from "../catalog/formats"
import { FieldProblemSchema } from "../catalog/validate"
import { GENERATIONS, type Generation } from "../compat"
import {
  AgentStateKeySchema,
  APPROVED_KEY_PATTERN,
  APPROVED_KEY_TYPES,
  KEY_APPROVAL_FUTURE_SKEW_SECONDS,
  KEY_APPROVAL_HASHES,
  KEY_APPROVAL_MAX_AGE_SECONDS,
  KEY_FINGERPRINT_PATTERN,
  KeyApprovalSchema,
  KeysBeatSchema,
  SERVER_ID_PATTERN,
} from "../keys"
import { InstantSchema } from "../platform-api"
import {
  AgentExchangeSchema,
  AgentStateSchema,
  HeartbeatSchema,
  ServerTokenSchema,
} from "../platform-api/agent"

const CONTRACT_ID = "https://pupitre.studio/contracts/agent/schema.json"

const COMMAND_SEPARATOR_RE = /[._]/

type JsonObject = Record<string, unknown>

export interface ContractSchema {
  $schema: string
  $id: string
  title: string
  protocol: number
  compatibility: readonly Generation[]
  $defs: Record<string, JsonObject | undefined>
}

function definitionName(cmd: string, suffix: "Params" | "Result"): string {
  const pascal = cmd
    .split(COMMAND_SEPARATOR_RE)
    .map((part) => part.charAt(0).toUpperCase() + part.slice(1))
    .join("")

  return `${pascal}${suffix}`
}

function commandDefinitions(): Record<string, z.ZodType> {
  const definitions: Record<string, z.ZodType> = {}

  for (const cmd of COMMAND_NAMES) {
    definitions[definitionName(cmd, "Params")] = COMMANDS[cmd].params
    definitions[definitionName(cmd, "Result")] = COMMANDS[cmd].result
  }

  return definitions
}

export const CONTRACT_DEFINITIONS: Readonly<Record<string, z.ZodType>> = {
  Request: RequestSchema,
  Event: EventSchema,
  LogEvent: LogEventSchema,
  StepEvent: StepEventSchema,
  SecretEvent: SecretEventSchema,
  FileEvent: FileEventSchema,
  Response: ResponseSchema,
  ProtocolError: ProtocolErrorSchema,
  ErrorCode: ProtocolErrorCodeSchema,
  RestrictedCommands: z.enum(RESTRICTED_COMMANDS),
  UnenrolledCommands: z.enum(UNENROLLED_COMMANDS),
  MigrationCommands: z.enum(MIGRATION_COMMANDS),
  LimitedCommands: z.enum(LIMITED_COMMANDS),
  ConfigRevision: ConfigRevisionSchema,
  Project: ProjectSchema,
  ...commandDefinitions(),
  InstallSecrets: InstallSecretsSchema,
  EnrollSecrets: EnrollSecretsSchema,
  HardenSudoSecrets: HardenSudoSecretsSchema,
  BackupSecrets: BackupSecretsSchema,
  BackupManifest: BackupManifestSchema,
  BackupDeclaration: BackupDeclarationSchema,
  BackupBeat: BackupBeatSchema,
  // Referenced, not inlined: each repeat would spill the product name into the agent binary.
  BackupPart: BackupPartSchema,
  BackupPartKey: BackupPartKeySchema,
  BackupLocation: BackupLocationSchema,
  KeyApproval: KeyApprovalSchema,
  AgentStateKey: AgentStateKeySchema,
  KeysBeat: KeysBeatSchema,
  Instant: InstantSchema,
  AgentExchange: AgentExchangeSchema,
  ServerToken: ServerTokenSchema,
  AgentState: AgentStateSchema,
  Heartbeat: HeartbeatSchema,
  Manifest: ManifestSchema,
  Field: FieldSchema,
  FieldProblem: FieldProblemSchema,
  Preset: PresetSchema,
}

export const CONTRACT_CONSTANTS: Readonly<Record<string, JsonObject>> = {
  ModuleIds: {
    type: "array",
    items: { type: "string" },
    const: MODULE_IDS,
  },
  MandatoryModules: {
    type: "array",
    items: { type: "string" },
    const: MANDATORY_MODULE_IDS,
  },
  RuntimeTools: {
    type: "array",
    items: { type: "string" },
    const: RUNTIME_TOOLS,
  },
  Presets: {
    type: "array",
    items: { $ref: "#/$defs/Preset" },
    const: PRESETS,
  },
  FieldFormats: {
    type: "object",
    const: FORMAT_PATTERNS,
  },
  Infisical: {
    type: "object",
    const: {
      default_domain: INFISICAL_DEFAULT_DOMAIN,
      client_id_pattern: INFISICAL_CLIENT_ID_PATTERN,
      client_id_max: INFISICAL_CLIENT_ID_MAX,
    },
  },
  Backup: {
    type: "object",
    const: {
      format: BACKUP_FORMAT,
      container: BACKUP_CONTAINER,
      kdf: BACKUP_KDF,
      id_pattern: BACKUP_ID_PATTERN,
      extra_path_pattern: BACKUP_EXTRA_PATH_PATTERN,
      database_item_pattern: BACKUP_DATABASE_ITEM_PATTERN,
      endpoint_pattern: BACKUP_ENDPOINT_PATTERN,
      bucket_pattern: BACKUP_BUCKET_PATTERN,
      region_pattern: BACKUP_REGION_PATTERN,
      name_pattern: BACKUP_NAME_PATTERN,
      name_max: BACKUP_NAME_MAX,
      project_item_pattern: BACKUP_PROJECT_ITEM_PATTERN,
      excluded_dirs: BACKUP_EXCLUDED_DIRS,
      home_paths: BACKUP_HOME_PATHS,
      home_excluded: BACKUP_HOME_EXCLUDED,
    },
  },
  // How many ports a process may reserve, and the capabilities an agent announces for the fields added since.
  ProjectRules: {
    type: "object",
    const: {
      port_span_max: PORT_SPAN_MAX,
      port_span_default: PORT_SPAN_DEFAULT,
      port_span_capability: PORT_SPAN_CAPABILITY,
      repo_capability: PROJECT_REPO_CAPABILITY,
      dir_capability: PROJECT_DIR_CAPABILITY,
      bare_capability: PROJECT_BARE_CAPABILITY,
      naming_capability: PROJECT_NAMING_CAPABILITY,
      affix_pattern: NAME_AFFIX_PATTERN.source,
      affix_max: NAME_AFFIX_MAX,
      dir_pattern: PROJECT_DIR_PATTERN.source,
      dir_max: PROJECT_DIR_MAX,
    },
  },
  DbQuery: {
    type: "object",
    const: DB_QUERY,
  },
  Follow: {
    type: "object",
    const: { limit_ms: FOLLOW_LIMIT_MS },
  },
  // No namespace nor header: they name the product, so the agent holds them itself, checked against the fixtures.
  KeyApprovalRules: {
    type: "object",
    const: {
      hashes: KEY_APPROVAL_HASHES,
      max_age_seconds: KEY_APPROVAL_MAX_AGE_SECONDS,
      future_skew_seconds: KEY_APPROVAL_FUTURE_SKEW_SECONDS,
      key_types: APPROVED_KEY_TYPES,
      key_pattern: APPROVED_KEY_PATTERN,
      fingerprint_pattern: KEY_FINGERPRINT_PATTERN,
      server_id_pattern: SERVER_ID_PATTERN,
    },
  },
}

export function stripDocumentKeys(schema: JsonObject): JsonObject {
  const { $schema: _schema, $id: _id, ...rest } = schema

  return rest
}

export function buildContractSchema(): ContractSchema {
  const registry = z.registry<{ id: string }>()

  for (const [name, schema] of Object.entries(CONTRACT_DEFINITIONS)) {
    registry.add(schema, { id: name })
  }

  const { schemas } = z.toJSONSchema(registry, {
    uri: (id) => `#/$defs/${id}`,
    target: "draft-2020-12",
    io: "input",
    unrepresentable: "any",
  })

  const $defs: Record<string, JsonObject> = {}

  for (const name of Object.keys(CONTRACT_DEFINITIONS)) {
    $defs[name] = stripDocumentKeys(schemas[name] as JsonObject)
  }

  for (const [name, definition] of Object.entries(CONTRACT_CONSTANTS)) {
    $defs[name] = definition
  }

  return {
    $schema: "https://json-schema.org/draft/2020-12/schema",
    $id: CONTRACT_ID,
    title: "Pupitre agent contract",
    protocol: PROTOCOL_VERSION,
    compatibility: GENERATIONS,
    $defs,
  }
}

export function renderContractSchema(): string {
  return `${JSON.stringify(buildContractSchema(), null, 2)}\n`
}
