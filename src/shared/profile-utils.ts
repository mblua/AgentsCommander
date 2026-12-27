import type {
  AgentConfig,
  CodingAgentEnv,
  CodingAgentProfilesConfig,
  ProfileAssignmentScope,
  ProfileCellConfig,
  Session,
} from "./types";
import { isEntityDirName } from "./entity-prefix";

function trimTrailingSlashes(path: string): string {
  let end = path.length;
  while (end > 0 && path[end - 1] === "/") end--;
  return path.slice(0, end);
}

export const PROFILE_LETTERS = Array.from({ length: 26 }, (_, index) =>
  String.fromCodePoint("A".codePointAt(0)! + index)
);

export interface ProfileResolutionPreview {
  requestedProfile: string;
  effectiveProfile: string;
  fallbackChain: string[];
  fallbackApplied: boolean;
}

export interface ArgvParseResult {
  argv: string[];
  error: string | null;
}

export const AC_REPLICA_ROOT_PLACEHOLDER = "%AC_REPLICA_ROOT%";
export const AC_WORKSPACE_ROOT_PLACEHOLDER = "%AC_WORKSPACE_ROOT%";
export const AC_MATRIX_ROOT_PLACEHOLDER = "%AC_MATRIX_ROOT%";
export const AC_PLACEHOLDERS = [
  AC_REPLICA_ROOT_PLACEHOLDER,
  AC_WORKSPACE_ROOT_PLACEHOLDER,
  AC_MATRIX_ROOT_PLACEHOLDER,
] as const;

export function isProfileLetter(value: string): boolean {
  return /^[A-Z]$/.test(value);
}

export function normalizeProfileLetter(value: string | null | undefined): string | null {
  if (!value) return null;
  const upper = value.trim().toUpperCase();
  return isProfileLetter(upper) ? upper : null;
}

export function sortedProfileLetters(profiles: CodingAgentProfilesConfig): string[] {
  const letters = new Set(Object.keys(profiles.profileSlots).filter(isProfileLetter));
  letters.add("A");
  return [...letters].sort((a, b) => Number(a > b) - Number(a < b));
}

export function resolveProfileLabel(
  profiles: CodingAgentProfilesConfig,
  agents: AgentConfig[],
  agentId: string | null | undefined,
  letter: string,
): string {
  // No first-agent (primigenio) inheritance: the fallback chain is own
  // per-agent label -> legacy shared slot label -> empty (bare letter). `agents`
  // stays in the signature so call sites are untouched; it is no longer read.
  const labels = profiles.profileLabelsByAgent;
  const own = agentId ? labels?.[agentId]?.[letter]?.trim() : "";
  const legacy = profiles.profileSlots[letter]?.label?.trim() ?? "";
  return own || legacy || "";
}

export function profileDisplayLabel(
  profiles: CodingAgentProfilesConfig,
  agents: AgentConfig[],
  agentId: string | null | undefined,
  letter: string,
): string {
  const name = resolveProfileLabel(profiles, agents, agentId, letter);
  return name ? `${letter}-${name.toUpperCase()}` : letter;
}

export function nextAvailableProfileLetter(
  profiles: CodingAgentProfilesConfig,
): string | null {
  const used = new Set(Object.keys(profiles.profileSlots));
  return PROFILE_LETTERS.find((letter) => !used.has(letter)) ?? null;
}

function cellForLetter(
  profiles: CodingAgentProfilesConfig,
  agentId: string,
  letter: string,
): ProfileCellConfig | null {
  const cell = profiles.profilesByAgent[agentId]?.[letter] ?? null;
  if (!cell?.enabled) return null;
  return cell;
}

export function profileCellCommandText(cell: ProfileCellConfig | null | undefined): string {
  return cell?.command ?? "";
}

export function composeEffectiveCommand(base: string, cell: string): string {
  const b = base.trim();
  const c = cell.trim();
  if (!b) return c;
  if (!c) return b;
  return `${b} ${c}`;
}

export function hasAcPlaceholder(value: string): boolean {
  return AC_PLACEHOLDERS.some((token) => value.includes(token));
}

export function deriveAcRoot(replicaPath: string | null | undefined): string | null {
  if (!replicaPath) return null;
  const parts = trimTrailingSlashes(replicaPath.replaceAll("\\", "/")).split("/");
  const idx = parts.lastIndexOf(".ac");
  if (idx < 0) return null;
  const sep = replicaPath.includes("\\") ? "\\" : "/";
  return parts.slice(0, idx + 1).join(sep);
}

export function deriveMatrixRoot(replicaPath: string | null | undefined): string | null {
  if (!replicaPath) return null;
  const acRoot = deriveAcRoot(replicaPath);
  if (!acRoot) return null;
  const parts = trimTrailingSlashes(replicaPath.replaceAll("\\", "/")).split("/");
  const leaf = parts.at(-1) ?? "";
  const parent = parts.at(-2) ?? "";
  if (!leaf.startsWith("__agent_") || !isEntityDirName(parent)) return null;
  const name = leaf.replace(/^__agent_/, "");
  const sep = replicaPath.includes("\\") ? "\\" : "/";
  return `${acRoot}${sep}_agent_${name}`;
}

export function expandAcPlaceholdersPreview(
  value: string,
  replicaRoot: string | null | undefined,
): string {
  if (!replicaRoot || !hasAcPlaceholder(value)) return value;
  let out = value.split(AC_REPLICA_ROOT_PLACEHOLDER).join(replicaRoot);
  const acRoot = deriveAcRoot(replicaRoot);
  if (acRoot) out = out.split(AC_WORKSPACE_ROOT_PLACEHOLDER).join(acRoot);
  const matrix = deriveMatrixRoot(replicaRoot);
  if (matrix) out = out.split(AC_MATRIX_ROOT_PLACEHOLDER).join(matrix);
  return out;
}

export function resolveProfilePreview(
  profiles: CodingAgentProfilesConfig,
  agentId: string,
  requested: string | null | undefined,
): ProfileResolutionPreview {
  const requestedProfile = normalizeProfileLetter(requested) ?? "A";
  const fallbackChain: string[] = [];
  let effectiveProfile = "A";

  for (
    let code = requestedProfile.codePointAt(0)!;
    code >= "A".codePointAt(0)!;
    code -= 1
  ) {
    const letter = String.fromCodePoint(code);
    fallbackChain.push(letter);
    if (letter === "A" || cellForLetter(profiles, agentId, letter)) {
      effectiveProfile = letter;
      break;
    }
  }

  return {
    requestedProfile,
    effectiveProfile,
    fallbackChain,
    fallbackApplied: requestedProfile !== effectiveProfile,
  };
}

export type ProfileBadgeKind = "match" | "configured" | "fallback" | "missing" | "invalid";

export function profileConfiguredElsewhere(
  profiles: CodingAgentProfilesConfig,
  agentId: string,
  letter: string,
): boolean {
  return Object.entries(profiles.profilesByAgent).some(
    ([id, cells]) => id !== agentId && Boolean(cells[letter]?.enabled),
  );
}

/**
 * A cell "holds" a profile slot when deleting that slot would
 * destroy something the user entered: an enabled cell changes launch behaviour
 * even with an empty command (see cellForLetter), and a disabled cell can still
 * carry a command, env or notes. A disabled, fully empty cell does not hold it.
 */
export function profileCellHoldsData(cell: ProfileCellConfig | null | undefined): boolean {
  if (!cell) return false;
  if (cell.enabled) return true;
  if ((cell.command ?? "").trim() !== "") return true;
  if (Object.keys(cell.env ?? {}).length > 0) return true;
  return (cell.notes ?? "").trim() !== "";
}

/**
 * Ids of the live coding agents that hold `letter`, in
 * `liveAgentIds` order (`settings.data.agents` order). Ids absent from
 * `liveAgentIds` are dead data with no UI that could clear them, so they are
 * not holders and the slot stays deletable; the slot delete removes them.
 */
export function profileSlotHolders(
  profiles: CodingAgentProfilesConfig,
  letter: string,
  liveAgentIds: readonly string[],
): string[] {
  return liveAgentIds.filter(
    (id) =>
      profileCellHoldsData(profiles.profilesByAgent[id]?.[letter]) ||
      (profiles.profileLabelsByAgent[id]?.[letter] ?? "").trim() !== "",
  );
}

export function profileBadgeKind(
  profiles: CodingAgentProfilesConfig,
  agentId: string,
  letter: string,
): Exclude<ProfileBadgeKind, "invalid"> {
  const cell = profiles.profilesByAgent[agentId]?.[letter];
  const configuredHere = letter === "A" || Boolean(cell?.enabled);
  if (configuredHere) {
    return letter === "A" ? "match" : "configured";
  }
  if (profileConfiguredElsewhere(profiles, agentId, letter)) return "missing";
  return resolveProfilePreview(profiles, agentId, letter).fallbackApplied
    ? "fallback"
    : "missing";
}

type ArgvQuote = "'" | '"';

function readQuotedStep(
  input: string,
  index: number,
  quote: ArgvQuote,
): { text: string; index: number; quote: ArgvQuote | null } {
  const char = input.charAt(index);
  if (char === "\\") {
    let slashCount = 0;
    while (input[index] === "\\") {
      slashCount += 1;
      index += 1;
    }
    if (input[index] === quote) {
      const text = "\\".repeat(Math.floor(slashCount / 2));
      if (slashCount % 2 === 1) {
        return { text: text + quote, index: index + 1, quote };
      } else {
        return { text, index: index + 1, quote: null };
      }
    } else {
      return { text: "\\".repeat(slashCount), index, quote };
    }
  } else if (char === quote) {
    return { text: "", index: index + 1, quote: null };
  } else {
    return { text: char, index: index + 1, quote };
  }
}

export function parseArgvText(input: string): ArgvParseResult {
  const argv: string[] = [];
  let current = "";
  let quote: ArgvQuote | null = null;

  for (let index = 0; index < input.length;) {
    const char = input.charAt(index);

    if (quote) {
      const step = readQuotedStep(input, index, quote);
      current += step.text;
      index = step.index;
      quote = step.quote;
      continue;
    }

    if (char === "'" || char === '"') {
      quote = char;
      index += 1;
      continue;
    }

    if (/\s/.test(char)) {
      if (current.length > 0) {
        argv.push(current);
        current = "";
      }
      index += 1;
      continue;
    }

    current += char;
    index += 1;
  }

  if (quote) return { argv: [], error: `Unclosed ${quote} quote` };
  if (current.length > 0) argv.push(current);
  return { argv, error: null };
}

function quoteArgvToken(token: string): string {
  if (token.length === 0) return '""';
  if (!/[\s"']/.test(token)) return token;

  let quoted = "";
  let slashCount = 0;
  for (const char of token) {
    if (char === "\\") {
      slashCount += 1;
      continue;
    }
    if (char === '"') {
      quoted += "\\".repeat(slashCount * 2 + 1);
      quoted += char;
      slashCount = 0;
      continue;
    }
    quoted += "\\".repeat(slashCount);
    slashCount = 0;
    quoted += char;
  }
  quoted += "\\".repeat(slashCount * 2);
  return `"${quoted}"`;
}

export function stringifyArgv(argv: string[]): string {
  return argv.map(quoteArgvToken).join(" ");
}

export function envKeyCompare(key: string): string {
  return key.trim().toUpperCase();
}

export function validateEnvRows(rows: CodingAgentEnv[]): string | null {
  const seen = new Set<string>();
  for (const row of rows) {
    if (!row.key.trim()) return "Environment variable keys cannot be empty.";
    const normalized = envKeyCompare(row.key);
    if (seen.has(normalized)) {
      return `Duplicate environment variable key: ${row.key.trim()}`;
    }
    seen.add(normalized);
  }
  return null;
}

export function hasEnabledEnvKey(rows: CodingAgentEnv[], key: string): boolean {
  const target = envKeyCompare(key);
  return rows.some((row) => row.enabled && envKeyCompare(row.key) === target);
}

/**
 * Env value display rule. A row's value is masked only when its key
 * starts with PASSWORD, matched case-insensitively on the trimmed key. Reuses
 * envKeyCompare (trim + uppercase) so the rule stays consistent with the rest
 * of the env-key handling. Display-only; values are stored as plaintext.
 */
export function shouldMaskEnvValue(key: string): boolean {
  return envKeyCompare(key).startsWith("PASSWORD");
}

export type EnvOrigin = "system" | "profile" | "accepted";

const MANAGED_HOME_ENV_KEYS = new Set([
  "CODEX_HOME",
  "CLAUDE_CONFIG_DIR",
  "CLAUDE_HOME",
]);

function isLiteralAbsolutePath(value: string): boolean {
  const v = value.trim();
  return /^[A-Za-z]:[\\/]/.test(v) || v.startsWith("/") || v.startsWith("\\\\");
}

export function profileEnvOrigin(key: string, value: string): EnvOrigin {
  if (MANAGED_HOME_ENV_KEYS.has(envKeyCompare(key))) {
    if (hasAcPlaceholder(value)) return "system";
    if (isLiteralAbsolutePath(value)) return "accepted";
  }
  return "profile";
}

export interface EffectiveEnvEntry {
  key: string;
  value: string;
  origin: EnvOrigin;
}

export function effectiveEnvProjection(
  agentEnvs: CodingAgentEnv[] | undefined,
  profileEnv: Record<string, string> | undefined,
  replicaRoot: string | null | undefined,
): EffectiveEnvEntry[] {
  const byKey = new Map<string, EffectiveEnvEntry>();
  for (const row of agentEnvs ?? []) {
    if (!row.enabled) continue;
    const key = row.key.trim();
    if (!key) continue;
    byKey.set(envKeyCompare(key), {
      key,
      value: expandAcPlaceholdersPreview(row.value, replicaRoot),
      origin: row.source === "system" ? "system" : "accepted",
    });
  }
  for (const [rawKey, rawValue] of Object.entries(profileEnv ?? {})) {
    const key = rawKey.trim();
    if (!key) continue;
    byKey.set(envKeyCompare(key), {
      key,
      value: expandAcPlaceholdersPreview(rawValue, replicaRoot),
      origin: profileEnvOrigin(key, rawValue),
    });
  }
  return [...byKey.values()].sort((a, b) => a.key.localeCompare(b.key));
}

export function executableTokenBasename(token: string): string {
  const normalized = token.replaceAll("\\", "/");
  const leaf = normalized.split("/").pop() || normalized;
  return leaf.replace(/\.[^.]+$/, "").toLowerCase();
}

export function executableBasename(command: string): string {
  const parsed = parseArgvText(command);
  const first = parsed.error ? command.trim().split(/\s+/)[0] ?? "" : parsed.argv[0] ?? "";
  return executableTokenBasename(first);
}

export function commandExecutableBasename(command: string): string {
  return executableBasename(command);
}

export function isCodexAgent(agent: AgentConfig): boolean {
  return agent.id.toLowerCase() === "codex" || executableBasename(agent.command) === "codex";
}

export function defaultInstructionsFilename(command: string): string {
  const stems = command.trim().split(/\s+/).filter(Boolean).map(executableTokenBasename);
  if (stems.some((s) => s.startsWith("claude"))) return "CLAUDE.md";
  if (stems.some((s) => s.startsWith("codex"))) return "AGENTS.md";
  return "AGENTS.md";
}

/** Copies `ANTIGRAVITY_PROFILE.instructions_max_bytes` from `src-tauri/src/session/profile.rs`;
 *  InstructionsFields.test.tsx keeps them in sync. */
export const ANTIGRAVITY_INSTRUCTIONS_MAX_BYTES = 24_000;

/** The size limit AC applies when the agent sets none; `null` means no limit. */
export function defaultInstructionsMaxBytes(command: string): number | null {
  const stem = commandExecutableStem(command);
  return stem === "agy" || stem === "antigravity" ? ANTIGRAVITY_INSTRUCTIONS_MAX_BYTES : null;
}

export const CLAUDE_CONTEXT_REGEX =
  String.raw`(?:^ {2}Context [░█]+|^.*?\[[^\]]+\] ctx|\| ctx) (\d{1,3})%|\| ctx --`;
export const CODEX_CONTEXT_REGEX = String.raw`^ {2}(?:.*· )?Context (\d{1,3})% used`;
export const PI_CONTEXT_REGEX = String.raw`^(?:.*? )?(\d{1,3})\.\d%/`;

export const ANTIGRAVITY_CONTEXT_REGEX = String.raw`(?:^|[ |])Ctx: (\d{1,3})%`;
export const ANTIGRAVITY_WEEKLY_QUOTA_REGEX = String.raw`(?:^|[ |])[Ww]eekly (\d{1,3})% used`;

export function suggestedContextRegex(command: string): string | null {
  const stem = commandExecutableStem(command);
  if (stem === "agy" || stem === "antigravity") return ANTIGRAVITY_CONTEXT_REGEX;
  const parsed = parseArgvText(command);
  const tokens = parsed.error
    ? command.trim().split(/\s+/).filter(Boolean)
    : parsed.argv;
  const directStem = executableTokenBasename(tokens[0] ?? "");
  const piExecutableStem =
    directStem === "cmd" && tokens[1]?.toLowerCase() === "/c"
      ? executableTokenBasename(tokens[2] ?? "")
      : directStem;
  if (piExecutableStem === "pi") return PI_CONTEXT_REGEX;

  const stems = command.trim().split(/\s+/).filter(Boolean).map(executableTokenBasename);
  if (stems.some((s) => s.startsWith("claude"))) return CLAUDE_CONTEXT_REGEX;
  if (stems.some((s) => s.startsWith("codex"))) return CODEX_CONTEXT_REGEX;
  return null;
}

/** A STARTING POINT for the 7-day quota pattern, not a guarantee: the
 *  statusline format is the user's own configuration, not something Claude Code
 *  fixes, so this matches only the common `... | 7d 28%` shape. The trailing `%` is
 *  REQUIRED, for the reason `context_scrape/rows.rs` pins: a narrow terminal truncates
 *  the row right-to-left, eating the `%` before a digit, and a pattern without it
 *  reports a confidently wrong number instead of failing closed. */
export const CLAUDE_WEEKLY_QUOTA_REGEX = String.raw`(?:^|[ |])7d (\d{1,3})%`;

/** Codex's weekly-quota row reads REMAINING, e.g. `Context 52% used · weekly 87% left`.
 *  The leading alternation accepts start-of-row or the character before the word, which on
 *  the observed row is the space after Codex's separator. The trailing ` left` is REQUIRED,
 *  for the reason `context_scrape/rows.rs` pins: a narrow terminal truncates the row
 *  right-to-left, and a pattern without the suffix reports a confidently wrong number instead
 *  of failing closed. `String.raw` keeps the six-character `\u00b7` escape, so the stored
 *  pattern is 40 ASCII bytes, the same bytes p1's Rust byte-pin test asserts.
 *  `[Ww]` not `(?i)`, because JS RegExp rejects inline flags. */
export const CODEX_WEEKLY_QUOTA_REGEX = String.raw`(?:^|[ \u00b7])[Ww]eekly (\d{1,3})% left`;

export type SuggestedQuotaSource = {
  kind: "screenRegex" | "screenRegexRemaining";
  pattern: string;
};

/** The executable token's stem, unwrapping `cmd /c <exe>`. Unlike the any-token scan in
 *  `suggestedContextRegex`, only the executable counts: `echo claude` is `echo`. */
export function commandExecutableStem(command: string): string {
  const parsed = parseArgvText(command);
  const tokens = parsed.error
    ? command.trim().split(/\s+/).filter(Boolean)
    : parsed.argv;
  const directStem = executableTokenBasename(tokens[0] ?? "");
  return directStem === "cmd" && tokens[1]?.toLowerCase() === "/c"
    ? executableTokenBasename(tokens[2] ?? "")
    : directStem;
}

export function suggestedQuotaSource(command: string): SuggestedQuotaSource | null {
  const stem = commandExecutableStem(command);
  if (stem === "agy" || stem === "antigravity") {
    return { kind: "screenRegex", pattern: ANTIGRAVITY_WEEKLY_QUOTA_REGEX };
  }
  if (stem.startsWith("claude")) return { kind: "screenRegex", pattern: CLAUDE_WEEKLY_QUOTA_REGEX };
  if (stem.startsWith("codex")) {
    return { kind: "screenRegexRemaining", pattern: CODEX_WEEKLY_QUOTA_REGEX };
  }
  return null;
}

/** The task adds a default for a new Codex agent and forbids any new default for
 *  Claude, so the restriction is a named function with its own test. */
export function defaultQuotaSourceForNewAgent(
  command: string,
): SuggestedQuotaSource | null {
  const suggested = suggestedQuotaSource(command);
  return suggested?.kind === "screenRegexRemaining" ? suggested : null;
}

export function agentNameFromPathOrSession(
  path: string | null | undefined,
  sessionName: string,
): string {
  if (path) {
    const leaf = trimTrailingSlashes(path.replaceAll("\\", "/")).split("/").pop() ?? "";
    const agent = leaf.replace(/^__?agent_/, "");
    if (agent) return agent;
  }
  const last = sessionName.split("/").pop();
  return last || sessionName;
}

export function targetProfileFqn(
  path: string | null | undefined,
  sessionName: string,
): string {
  if (path) {
    const normalized = trimTrailingSlashes(path.replaceAll("\\", "/"));
    const parts = normalized.split("/");
    const acIndex = parts.lastIndexOf(".ac");
    if (acIndex > 0) {
      const project = parts[acIndex - 1];
      const agent = agentNameFromPathOrSession(path, sessionName);
      return `${project}:${agent}`;
    }
  }
  return agentNameFromPathOrSession(path, sessionName);
}

export function isAcAgentPath(path: string | null | undefined): boolean {
  if (!path) return false;
  const normalized = trimTrailingSlashes(path.replaceAll("\\", "/"));
  const parts = normalized.split("/");
  const leaf = parts.at(-1) ?? "";
  return parts.includes(".ac") && /^__?agent_/.test(leaf);
}

export function isWgReplicaPath(path: string | null | undefined): boolean {
  if (!path) return false;
  const parts = trimTrailingSlashes(path.replaceAll("\\", "/")).split("/");
  const leaf = parts.at(-1) ?? "";
  const parent = parts.at(-2) ?? "";
  return parts.includes(".ac") && leaf.startsWith("__agent_") && isEntityDirName(parent);
}

export function shouldOfferRestartAfterAssign(
  selection: { scope: ProfileAssignmentScope; restartSessions: boolean },
  session: Pick<Session, "status" | "workingDirectory"> | undefined,
): boolean {
  if (selection.scope !== "replica") return false;
  if (selection.restartSessions) return false;
  if (!session) return false;
  if (!isWgReplicaPath(session.workingDirectory)) return false;
  return typeof session.status === "string";
}

export function sessionProfileBadge(
  session: Pick<
    Session,
    | "requestedProfile"
    | "effectiveProfile"
    | "profileFallbackApplied"
  >
): string | null {
  if (!session.requestedProfile && !session.effectiveProfile) return null;
  if (
    session.profileFallbackApplied &&
    session.requestedProfile &&
    session.effectiveProfile
  ) {
    return `${session.requestedProfile}->${session.effectiveProfile}`;
  }
  return session.effectiveProfile ?? session.requestedProfile;
}

/**
 * Second badge for a profile matched by a weak tier (label or command
 * instead of the content hash). `null` means "add no second badge": hash tier,
 * absent, null or unknown tier, or no effective letter to print. The original
 * letter is deliberately never shown. Separate from `sessionProfileBadge` so
 * that function's output (search text) stays unchanged.
 */
export function sessionTierBadge(
  session: Pick<Session, "effectiveProfile" | "matchTier">
): { text: string; title: string } | null {
  const letter = session.effectiveProfile;
  if (!letter) return null;
  if (session.matchTier === "labelAndLetter") {
    return {
      text: `${letter}·name`,
      title: `Matched by coding-agent name, not by configuration. Effective profile: ${letter}.`,
    };
  }
  if (session.matchTier === "commandAndLetter") {
    return {
      text: `${letter}·cmd`,
      title: `Matched by command, not by name or configuration. Effective profile: ${letter}.`,
    };
  }
  return null;
}

const ORPHAN_NOTICE_CLAUSE: Record<string, string> = {
  hash: "configuration",
  labelAndLetter: "name",
  commandAndLetter: "command",
};

/**
 * The row notice for a stored coding-agent reference that was not
 * found, so another profile was adopted in its place. `null` means "no
 * notice": no tier, an unknown tier, no label or letter to print, or a hash
 * match on the same letter. The hash tier compares the two letters instead of
 * trusting presence, so it stays correct if the backend ever sets the field
 * unconditionally.
 */
export function sessionOrphanNotice(
  session: Pick<Session, "agentLabel" | "effectiveProfile" | "matchTier" | "originalProfileLetter">
): { text: string } | null {
  const codingAgent = session.agentLabel;
  const letter = session.effectiveProfile;
  if (!codingAgent || !letter || !session.matchTier) return null;
  if (!Object.hasOwn(ORPHAN_NOTICE_CLAUSE, session.matchTier)) return null;
  if (session.matchTier === "hash") {
    const saved = session.originalProfileLetter;
    if (!saved || saved === letter) return null;
  }
  const clause = ORPHAN_NOTICE_CLAUSE[session.matchTier];
  return { text: `Saved coding agent not found. Using ${codingAgent} ${letter}, same ${clause}.` };
}

/**
 * Dismissal key for the orphan notice: one per agent per app run. It
 * holds no session id, so a relaunch of the agent keeps the dismissal.
 */
export function orphanNoticeKey(
  session: Pick<Session, "workingDirectory" | "agentId">
): string | null {
  if (!session.workingDirectory || !session.agentId) return null;
  return `${session.workingDirectory}\u001f${session.agentId}`;
}
