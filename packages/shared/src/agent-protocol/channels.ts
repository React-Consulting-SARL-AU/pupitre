import type { CommandName } from "./index"
import { DEFAULT_TIMEOUT_MS } from "./timeouts"

// A followed journal holds its channel while it is read, beside the gestures that must not wait.
export const FOLLOW_CHANNEL_COMMANDS = [
  "project.logs",
  "service.logs",
] as const satisfies readonly CommandName[]

// Browsing waits behind nothing else; a second session opens while a preview holds the first.
export const FILES_CHANNEL_COMMANDS = [
  "fs.list",
  "fs.stat",
  "fs.read",
  "fs.write",
  "fs.mkdir",
  "fs.rename",
  "fs.remove",
] as const satisfies readonly CommandName[]

// With `recursive: true` they empty a whole folder, each on a session of its own.
export const REMOVAL_CHANNEL_COMMANDS = [
  "fs.remove",
] as const satisfies readonly CommandName[]

// Quick to answer but channel-holding: a git fetch from a far remote.
export const WORK_CHANNEL_COMMANDS = [
  "project.git_status",
] as const satisfies readonly CommandName[]

// A command allowed longer than this rides the work channel.
export const WORK_CHANNEL_ABOVE_MS = DEFAULT_TIMEOUT_MS

// Cut mid-run, these are taken up again from the agent's journal instead of failing.
export const RESUMABLE_COMMANDS = [
  "install",
  "upgrade",
] as const satisfies readonly CommandName[]

// Their answers carry a credential: kept off any path that would hold it in a screen's state.
export const CREDENTIAL_COMMANDS = [
  "service.status",
  "db.url",
  "service.secret",
  "agent.pair",
] as const satisfies readonly CommandName[]
