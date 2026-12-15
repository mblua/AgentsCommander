import type { SessionAction, SessionFifo } from "../../shared/session-fifo";
import type { AgentConfig, AppSettings } from "../../shared/types";
import type { TempRoomAgentChoice } from "../../shared/temp-rooms";
import { readTutorialFlags } from "../../shared/tutorial-settings";
import { FEATURE_FLAGS, featureFlagValue } from "./settings/featureFlags";

export function sessionFifoOf(value?: SessionFifo): SessionFifo {
  const timing = (action: SessionAction) => ({
    queueTimeoutSeconds: value?.[action]?.queueTimeoutSeconds ?? 0,
    inactivityRequiredTime:
      value?.[action]?.inactivityRequiredTime ?? (action === "handoff" ? 30 : 0),
  });
  return {
    message: timing("message"),
    handoff: timing("handoff"),
    close: timing("close"),
    purge: timing("purge"),
  };
}

function mergeSessionFifo(draft: AppSettings, fresh: AppSettings, seed: AppSettings | null) {
  const result = sessionFifoOf(draft.sessionFifo);
  if (!seed) return result;
  const initial = sessionFifoOf(seed.sessionFifo);
  const latest = sessionFifoOf(fresh.sessionFifo);
  for (const action of Object.keys(result) as SessionAction[]) {
    for (const field of ["queueTimeoutSeconds", "inactivityRequiredTime"] as const) {
      if (result[action][field] === initial[action][field]) {
        result[action][field] = latest[action][field];
      }
    }
  }
  return result;
}

function featureFlagFields(draft: AppSettings, fresh: AppSettings, seed: AppSettings | null) {
  return Object.fromEntries(FEATURE_FLAGS.map((flag) => {
    const key = flag.key;
    const edited = seed
      ? featureFlagValue(draft, flag) !== featureFlagValue(seed, flag)
      : typeof draft[key] === "boolean";
    // An absent fresh value must also replace the draft entry before serialization.
    return [key, edited ? featureFlagValue(draft, flag) : fresh[key]];
  }));
}

type ProjectSkillSeeding = NonNullable<AppSettings["projectSkillSeeding"]>;
type SkillFlag = keyof ProjectSkillSeeding;
const SKILL_FLAGS: SkillFlag[] = ["questionBoard", "selfHandoff"];

/** #5914 Save payload: the backend applies only the flags named in `saveChanges`. */
export type SkillSeedingSavePayload = AppSettings & {
  projectSkillSeeding: ProjectSkillSeeding & { saveChanges: Partial<ProjectSkillSeeding> };
};

/** #5914 Effective switch; a missing object or flag means on. */
export function projectSkillSeedingOf(s: AppSettings | null | undefined): ProjectSkillSeeding {
  return {
    questionBoard: s?.projectSkillSeeding?.questionBoard ?? true,
    selfHandoff: s?.projectSkillSeeding?.selfHandoff ?? true,
  };
}

/**
 * #5914 IPC payload only: names the flags the user changed in this modal (every flag when there
 * is no modal seed). Never keep the result as modal or store state.
 */
export function withSkillSeedingChanges(
  payload: AppSettings, draft: AppSettings | null | undefined, modalSeed: AppSettings | null,
): SkillSeedingSavePayload {
  const d = projectSkillSeedingOf(draft);
  const s = modalSeed ? projectSkillSeedingOf(modalSeed) : null;
  const saveChanges: Partial<ProjectSkillSeeding> = {};
  for (const flag of SKILL_FLAGS) if (!s || d[flag] !== s[flag]) saveChanges[flag] = d[flag];
  return { ...payload, projectSkillSeeding: { ...projectSkillSeedingOf(payload), saveChanges } };
}

/**
 * #5914 Saves `next` with only this modal's changed skill flags, then sets `next`'s flags to the
 * backend's saved value (the settings file decides; another window may have changed it). A failed
 * save rejects. Once the save is committed, a failed re-read does not fail the Save: `next` takes
 * the draft's flags (the flags this save wrote, plus the modal's view of the rest), so the modal
 * seed advances and the rest of the Save (snapshots, API server, close) still runs.
 */
export async function saveSkillAwareDraft(
  next: AppSettings, draft: AppSettings | null | undefined, modalSeed: AppSettings | null,
  api: { saveDraft(s: AppSettings): Promise<void>; get(): Promise<AppSettings> },
): Promise<void> {
  await api.saveDraft(withSkillSeedingChanges(next, draft, modalSeed));
  let saved: AppSettings | null | undefined = draft;
  try {
    saved = await api.get();
  } catch {
    // Committed save, unreadable refresh: keep the draft's flags (see above).
  }
  next.projectSkillSeeding = projectSkillSeedingOf(saved);
}

function normalizeAgentInstructionsFilename(agent: AgentConfig): AgentConfig {
  const trimmed = agent.instructionsFilename?.trim();
  if (trimmed) return { ...agent, instructionsFilename: trimmed };
  const { instructionsFilename: _drop, ...rest } = agent;
  return rest;
}

function normalizeAgentConfigSeed(agent: AgentConfig): AgentConfig {
  const dest = agent.configSeed?.dest?.trim();
  if (agent.configSeed?.enabled && dest) {
    return { ...agent, configSeed: { enabled: true, dest } };
  }
  const { configSeed: _drop, ...rest } = agent;
  return rest;
}

function normalizeAgentContextRegex(agent: AgentConfig): AgentConfig {
  if (agent.contextRegex?.trim()) return agent; // kept BYTE-FOR-BYTE
  const { contextRegex: _drop, ...rest } = agent;
  return rest;
}

function normalizeAgentBackend(agent: AgentConfig): AgentConfig {
  const kind = agent.backend?.kind ?? "localProcess";
  if (kind === "localProcess") {
    const { backend: _drop, ...rest } = agent;
    return rest;
  }

  const image = agent.backend?.image?.trim();
  return {
    ...agent,
    backend: image ? { kind, image } : { kind },
  };
}

function webServerFields(draft: AppSettings, fresh: AppSettings, modalSeed: AppSettings | null) {
  return modalSeed
    ? {
        webServerEnabled: Object.is(draft.webServerEnabled, modalSeed.webServerEnabled)
          ? fresh.webServerEnabled
          : draft.webServerEnabled,
        webServerPort: Object.is(draft.webServerPort, modalSeed.webServerPort)
          ? fresh.webServerPort
          : draft.webServerPort,
        webServerBind: Object.is(draft.webServerBind, modalSeed.webServerBind)
          ? fresh.webServerBind
          : draft.webServerBind,
      }
    : {};
}

function apiServerFields(draft: AppSettings, fresh: AppSettings, modalSeed: AppSettings | null) {
  return modalSeed
    ? {
        apiServerPort: Object.is(draft.apiServerPort, modalSeed.apiServerPort)
          ? fresh.apiServerPort
          : draft.apiServerPort,
        apiServerBind: Object.is(draft.apiServerBind, modalSeed.apiServerBind)
          ? fresh.apiServerBind
          : draft.apiServerBind,
      }
    : {};
}

// Keys only written outside the modal (verified: no modal edit); fresh disk wins.
const OUTSIDE_WRITER_KEYS = [
  "mainSidebarWidth",
  "mainSidebarSide",
  "sidebarZoom",
  "terminalZoom",
  "mainZoom",
  "sidebarGeometry",
  "terminalGeometry",
  "alwaysShowSelectedWorkgroup",
  "coordSortByActivity",
  "onboardingDismissed",
  "themeLight",
  "mainResourceMonitorAttached",
  "watchersGeometry",
  "autoSelfClearByAgent",
] as const satisfies readonly (keyof AppSettings)[];

type WithTempRoom = AppSettings & { tempRoomAgent?: TempRoomAgentChoice };

function outsideWriterFields(draft: AppSettings, fresh: AppSettings) {
  const { tempRoomAgent: _drop, ...rest } = draft as WithTempRoom;
  const choice = (fresh as WithTempRoom).tempRoomAgent;
  const picked = Object.fromEntries(OUTSIDE_WRITER_KEYS.map((key) => [key, fresh[key]]));
  return {
    rest,
    picked: {
      ...picked,
      ...readTutorialFlags(fresh),
      ...(choice ? { tempRoomAgent: choice } : {}),
    } as Partial<WithTempRoom>,
  };
}

export function mergeSettingsForSavePreservingProjects(
  draft: AppSettings,
  fresh: AppSettings,
  modalSeed: AppSettings | null = null
): AppSettings {
  const outside = outsideWriterFields(draft, fresh);
  return {
    ...outside.rest,
    ...webServerFields(draft, fresh, modalSeed),
    ...apiServerFields(draft, fresh, modalSeed),
    ...outside.picked,
    sessionFifo: mergeSessionFifo(draft, fresh, modalSeed),
    responseCloseEnabled: modalSeed && (draft.responseCloseEnabled ?? true) === (modalSeed.responseCloseEnabled ?? true)
      ? (fresh.responseCloseEnabled ?? true)
      : (draft.responseCloseEnabled ?? true),
    responseCloseIdleSeconds: modalSeed &&
      (draft.responseCloseIdleSeconds ?? 60) === (modalSeed.responseCloseIdleSeconds ?? 60)
      ? (fresh.responseCloseIdleSeconds ?? 60)
      : (draft.responseCloseIdleSeconds ?? 60),
    roomIdleConfirmationSeconds: modalSeed && (draft.roomIdleConfirmationSeconds ?? 15) === (modalSeed.roomIdleConfirmationSeconds ?? 15)
      ? (fresh.roomIdleConfirmationSeconds ?? 15)
      : (draft.roomIdleConfirmationSeconds ?? 15),
    agents: draft.agents
      .map(normalizeAgentInstructionsFilename)
      .map(normalizeAgentConfigSeed)
      .map(normalizeAgentContextRegex)
      .map((agent) => draft.containerOptionsEnabled === true ? normalizeAgentBackend(agent) : agent),
    projectPaths: fresh.projectPaths ?? [],
    projectPath: fresh.projectPath ?? null,
    archivedProjectPaths: fresh.archivedProjectPaths ?? [],
    terminalSnapshotsEnabled: fresh.terminalSnapshotsEnabled,
    ...featureFlagFields(draft, fresh, modalSeed),
  };
}
