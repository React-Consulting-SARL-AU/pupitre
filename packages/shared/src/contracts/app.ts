import { z } from "zod"
import { PRIVILEGE_ESCALATIONS } from "../agent-protocol"
import {
  CREDENTIAL_COMMANDS,
  FILES_CHANNEL_COMMANDS,
  FOLLOW_CHANNEL_COMMANDS,
  REMOVAL_CHANNEL_COMMANDS,
  RESUMABLE_COMMANDS,
  WORK_CHANNEL_ABOVE_MS,
  WORK_CHANNEL_COMMANDS,
} from "../agent-protocol/channels"
import {
  COMMAND_TIMEOUTS_MS,
  DEFAULT_TIMEOUT_MS,
  FOLLOW_TIMEOUT_MS,
} from "../agent-protocol/timeouts"
import { CONNECTION_KINDS } from "../catalog"
import { KEY_APPROVAL_HEADER, KEY_APPROVAL_NAMESPACE } from "../keys"
import { LEGAL_CONTACTS, PUPITRE_ORIGINS } from "../legal"
import { FREE_SERVERS } from "../plans"
import { DESKTOP_CLIENT_ID, PLATFORM_API_PATH } from "../platform-api"
import {
  AGENT_RELEASE_PUBLIC_KEY,
  APP_UPDATE_FORMATS,
  APP_UPDATE_MANIFEST,
  AppUpdateBuildSchema,
  AppUpdateManifestSchema,
  DESKTOP_ARCHITECTURES,
  DESKTOP_SYSTEMS,
  RELEASE_CHANNELS,
  SEMVER_PATTERN,
} from "../releases"
import { stripDocumentKeys } from "./index"

const CONTRACT_ID = "https://pupitre.studio/contracts/app/schema.json"

type JsonObject = Record<string, unknown>

export interface AppContract {
  $schema: string
  $id: string
  title: string
  $defs: Record<string, JsonObject>
}

// What the desktop app reads beside the agent's schema: the tables that live only in TypeScript, and its own update feed.
export const APP_CONTRACT_DEFINITIONS: Readonly<Record<string, z.ZodType>> = {
  AppUpdateManifest: AppUpdateManifestSchema,
  AppUpdateBuild: AppUpdateBuildSchema,
}

export const APP_CONTRACT_CONSTANTS: Readonly<Record<string, JsonObject>> = {
  CommandTimeouts: {
    type: "object",
    const: {
      default_ms: DEFAULT_TIMEOUT_MS,
      follow_ms: FOLLOW_TIMEOUT_MS,
      commands: COMMAND_TIMEOUTS_MS,
    },
  },
  // `unprotects`: `protected: false` on the object at that path or any of its `processes`; `flag`: `true` at that path.
  PrivilegeEscalations: {
    type: "object",
    const: PRIVILEGE_ESCALATIONS,
  },
  Channels: {
    type: "object",
    const: {
      follow: FOLLOW_CHANNEL_COMMANDS,
      files: FILES_CHANNEL_COMMANDS,
      removal: REMOVAL_CHANNEL_COMMANDS,
      work: WORK_CHANNEL_COMMANDS,
      work_above_ms: WORK_CHANNEL_ABOVE_MS,
      resumable: RESUMABLE_COMMANDS,
      credential: CREDENTIAL_COMMANDS,
    },
  },
  ConnectionKinds: {
    type: "array",
    items: { type: "string" },
    const: CONNECTION_KINDS,
  },
  // Kept out of schema.json: they name the product, which the agent's contract must not.
  KeyApprovals: {
    type: "object",
    const: {
      namespace: KEY_APPROVAL_NAMESPACE,
      header: KEY_APPROVAL_HEADER,
    },
  },
  Platform: {
    type: "object",
    const: {
      origins: {
        site: PUPITRE_ORIGINS.site,
        app: PUPITRE_ORIGINS.app,
        downloads: PUPITRE_ORIGINS.downloads,
        dev_tunnel: PUPITRE_ORIGINS.devTunnel,
        dev_console: PUPITRE_ORIGINS.devConsole,
      },
      api_path: PLATFORM_API_PATH,
      support_contact: LEGAL_CONTACTS.support,
      desktop_client_id: DESKTOP_CLIENT_ID,
      free_servers: FREE_SERVERS,
    },
  },
  Releases: {
    type: "object",
    const: {
      public_key: AGENT_RELEASE_PUBLIC_KEY,
      semver_pattern: SEMVER_PATTERN,
      channels: RELEASE_CHANNELS,
      systems: DESKTOP_SYSTEMS,
      architectures: DESKTOP_ARCHITECTURES,
      update_formats: APP_UPDATE_FORMATS,
      update_manifest: APP_UPDATE_MANIFEST,
    },
  },
}

export function buildAppContract(): AppContract {
  const registry = z.registry<{ id: string }>()

  for (const [name, schema] of Object.entries(APP_CONTRACT_DEFINITIONS)) {
    registry.add(schema, { id: name })
  }

  const { schemas } = z.toJSONSchema(registry, {
    uri: (id) => `#/$defs/${id}`,
    target: "draft-2020-12",
    io: "input",
    unrepresentable: "any",
  })

  const $defs: Record<string, JsonObject> = {}

  for (const name of Object.keys(APP_CONTRACT_DEFINITIONS)) {
    $defs[name] = stripDocumentKeys(schemas[name] as JsonObject)
  }

  return {
    $schema: "https://json-schema.org/draft/2020-12/schema",
    $id: CONTRACT_ID,
    title: "Pupitre app contract",
    $defs: { ...$defs, ...APP_CONTRACT_CONSTANTS },
  }
}

export function renderAppContract(): string {
  return `${JSON.stringify(buildAppContract(), null, 2)}\n`
}
