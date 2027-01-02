import { Accessor, Show, createSignal } from "solid-js";
import type {
  AcWorkgroup,
  AcAgentReplica,
  Session,
  TelegramBotConfig,
  OffReason,
} from "../../../../shared/types";
import { WindowAPI, TelegramAPI, SettingsAPI, CoManagedAPI } from "../../../../shared/ipc";
import {
  isInactiveResetCleanCloseInFlight,
  isResetCleanCloseInFlight,
  requestCoordinatorClose,
  requestCoordinatorResetCleanClose,
  requestInactiveCoordinatorResetCleanClose,
} from "../../../stores/coordinator-close";
import { sessionsStore } from "../../../stores/sessions";
import { bridgesStore } from "../../../stores/bridges";
import { automationIdPart } from "../../replica-repo-badges";
import { replicaSessionName } from "../../room-session";
import {
  coManagedReasonTextOf,
  coManagedReasonFromState,
  coManagedGloballyEnabled,
  coManagedErrorText,
  isSessionLive,
} from "../rows/Identity";
import type { ActionPosition } from "./MenuPosition";

interface ReplicaActionsProps {
  position: ActionPosition;
  restartReplicaSessionCore: (
    sessionId: string,
    agentId?: string,
    requestedProfile?: string | null,
  ) => Promise<void>;
}

export function createReplicaActions({
  restartReplicaSessionCore,
  position,
}: ReplicaActionsProps) {
  const {
    closeReplicaCtxMenu,
    replicaCtxMenu,
    currentMenuEpoch,
    advanceReplicaCtxMenuEpoch,
    setReplicaTelegramBotMenu,
    reclampReplicaCtxMenu,
    replicaTelegramBotMenu,
  } = position;

  const restartReplicaSession = async (
    sessionId: string,
    agentId?: string,
    requestedProfile?: string | null,
  ) => {
    closeReplicaCtxMenu();
    await restartReplicaSessionCore(sessionId, agentId, requestedProfile);
  };

  const toggleReplicaDetach = async (sessionId: string) => {
    closeReplicaCtxMenu();
    try {
      if (sessionsStore.isDetached(sessionId)) {
        await WindowAPI.attach(sessionId);
      } else {
        await WindowAPI.detach(sessionId);
      }
    } catch (e) {
      console.error("Failed to toggle detached session:", e);
    }
  };

  const activeReplicaMenu = () => {
    const m = replicaCtxMenu();
    return m?.kind === "active" ? m : null;
  };
  const inactiveReplicaMenu = () => {
    const m = replicaCtxMenu();
    return m?.kind === "inactive" ? m : null;
  };
  // Per-room Co-managed enablement lives in the orchestrator's
  // replica menu. `co_managed_get` reads the stored flag;
  // `co_managed_effective_state` answers WHY the room is not effective for
  // the orchestrator session. Every continuation is pinned to the menu
  // epoch and identity it started under, so close, A->B replacement, and
  // disposal turn late reads/writes into no-ops. Enabling alone never
  // lights the dot: only a real capture cycle does.
  type CoManagedMenuToken = {
    epoch: number;
    wgPath: string;
    replicaPath: string;
    sessionId: string | null;
  };
  const [coManagedEnabled, setCoManagedEnabled] = createSignal<boolean | null>(null);
  const [coManagedReason, setCoManagedReason] = createSignal<OffReason | null>(null);
  const [coManagedError, setCoManagedError] = createSignal<string | null>(null);
  const [coManagedBusy, setCoManagedBusy] = createSignal(false);
  let coManagedToken: CoManagedMenuToken | null = null;
  const coManagedTokenLive = (token: CoManagedMenuToken) => {
    const m = replicaCtxMenu();
    return (
      token === coManagedToken &&
      token.epoch === currentMenuEpoch() &&
      !!m &&
      m.wg.path === token.wgPath &&
      m.replica.path === token.replicaPath &&
      (m.kind === "active" ? m.sessionId : null) === token.sessionId
    );
  };
  const coManagedReasonLine = () => {
    const reason = coManagedReason();
    return reason === null ? null : coManagedReasonTextOf(reason);
  };
  // Unknown state, a pending read/write, or an off room with a visible
  // blocker cannot be activated. An enabled room stays clickable so the
  // user can always turn it off.
  const coManagedDisabled = () =>
    coManagedBusy() ||
    coManagedEnabled() === null ||
    (coManagedEnabled() === false && coManagedReasonLine() !== null);
  const startCoManagedMenu = (
    wg: AcWorkgroup,
    replica: AcAgentReplica,
    sessionId: string | null,
  ) => {
    setCoManagedEnabled(null);
    setCoManagedReason(null);
    setCoManagedError(null);
    setCoManagedBusy(false);
    coManagedToken = null;
    if (!replica.isCoordinator) return;
    const token: CoManagedMenuToken = {
      epoch: currentMenuEpoch(),
      wgPath: wg.path,
      replicaPath: replica.path,
      sessionId,
    };
    coManagedToken = token;
    setCoManagedBusy(true);
    void (async () => {
      try {
        const config = await CoManagedAPI.get(token.wgPath);
        if (!coManagedTokenLive(token)) return;
        setCoManagedEnabled(config.enabled);
        if (token.sessionId) {
          const state = await CoManagedAPI.effectiveState(token.wgPath, token.sessionId);
          if (!coManagedTokenLive(token)) return;
          setCoManagedReason(coManagedReasonFromState(state));
        }
      } catch (err) {
        if (!coManagedTokenLive(token)) return;
        setCoManagedError(coManagedErrorText(err));
      }
      setCoManagedBusy(false);
    })();
  };
  const toggleCoManaged = async () => {
    const token = coManagedToken;
    const current = coManagedEnabled();
    if (!token || !coManagedTokenLive(token) || coManagedDisabled() || current === null) return;
    setCoManagedBusy(true);
    setCoManagedError(null);
    try {
      // Never optimistically flip: a failed call leaves the stored value.
      const config = await CoManagedAPI.setEnabled(token.wgPath, !current);
      if (!coManagedTokenLive(token)) return;
      setCoManagedEnabled(config.enabled);
      if (token.sessionId) {
        // Phase 4 raises or releases the reader inside set_enabled, so one
        // re-query is all the reason line needs.
        const state = await CoManagedAPI.effectiveState(token.wgPath, token.sessionId);
        if (!coManagedTokenLive(token)) return;
        setCoManagedReason(coManagedReasonFromState(state));
      }
    } catch (err) {
      if (!coManagedTokenLive(token)) return;
      setCoManagedError(coManagedErrorText(err));
    }
    setCoManagedBusy(false);
  };
  const renderCoManagedMenuItem = (
    kind: "active" | "inactive",
    menu: () => { wg: AcWorkgroup; replica: AcAgentReplica },
  ) => {
    const testId = () => `replica.coManaged.${kind}.${automationIdPart(menu().replica.path)}`;
    return (
      <Show when={coManagedGloballyEnabled() && menu().replica.isCoordinator}>
        <button
          class="session-context-option"
          classList={{ "context-option-disabled": coManagedDisabled() }}
          disabled={coManagedDisabled()}
          aria-pressed={coManagedEnabled() === true}
          title="Let Jev read this room's orchestrator activity and route it when the room is idle"
          onClick={() => void toggleCoManaged()}
          data-ac-testid={testId()}
          data-ac-state={coManagedEnabled() ? "on" : "off"}
        >
          <span class="session-context-option-check">{coManagedEnabled() ? "\u2713" : ""}</span>
          <span>Co-managed</span>
        </button>
        <Show when={coManagedReasonLine()}>
          {(line) => (
            <div class="session-context-note" data-ac-testid={`${testId()}.reason`}>
              {line()}
            </div>
          )}
        </Show>
        <Show when={coManagedError()}>
          {(text) => (
            <div class="session-context-error" data-ac-testid={`${testId()}.error`}>
              {text()}
            </div>
          )}
        </Show>
      </Show>
    );
  };
  const activeReplicaMenuSession = () => {
    const menu = activeReplicaMenu();
    return menu
      ? sessionsStore.sessions.find((session) => session.id === menu.sessionId)
      : undefined;
  };
  const activeReplicaMenuBridge = () => {
    const menu = activeReplicaMenu();
    return menu ? bridgesStore.getBridge(menu.sessionId) : undefined;
  };

  type ReplicaTelegramInvocation = {
    epoch: number;
    sessionId: string;
    startedLive: boolean;
    startingBridge: NonNullable<ReturnType<typeof bridgesStore.getBridge>> | null;
  };
  const currentReplicaTelegramInvocation = (
    token: ReplicaTelegramInvocation,
  ): Session | null => {
    if (!token.startedLive || currentMenuEpoch() !== token.epoch) return null;
    const menu = activeReplicaMenu();
    if (menu?.sessionId !== token.sessionId) return null;
    const session = sessionsStore.sessions.find(
      (candidate) => candidate.id === token.sessionId,
    );
    if (!session || !isSessionLive(session)) return null;
    const bridge = bridgesStore.getBridge(token.sessionId) ?? null;
    return bridge === token.startingBridge ? session : null;
  };

  const handleReplicaTelegramAction = async (event: MouseEvent, sessionId: string) => {
    event.stopPropagation();
    if (activeReplicaMenu()?.sessionId !== sessionId) return;
    const session = sessionsStore.sessions.find((candidate) => candidate.id === sessionId);
    const startingBridge = bridgesStore.getBridge(sessionId) ?? null;
    const startedLive = !!session && isSessionLive(session);
    const epoch = advanceReplicaCtxMenuEpoch();
    const token: ReplicaTelegramInvocation = {
      epoch,
      sessionId,
      startedLive,
      startingBridge,
    };

    if (!session || !startedLive) {
      closeReplicaCtxMenu();
      return;
    }
    if (startingBridge) {
      closeReplicaCtxMenu();
      await TelegramAPI.detach(sessionId);
      return;
    }

    let settings: Awaited<ReturnType<typeof SettingsAPI.get>>;
    try {
      settings = await SettingsAPI.get();
    } catch (error) {
      if (currentReplicaTelegramInvocation(token)) throw error;
      return;
    }

    if (!currentReplicaTelegramInvocation(token)) return;
    const bots = settings.telegramBots || [];
    if (bots.length === 0) {
      closeReplicaCtxMenu();
      return;
    }
    if (bots.length === 1 && bots[0] !== undefined) {
      closeReplicaCtxMenu();
      await TelegramAPI.attach(sessionId, bots[0].id);
      return;
    }

    setReplicaTelegramBotMenu({ epoch, sessionId, bots });
    reclampReplicaCtxMenu({ epoch, sessionId });
  };

  const handleReplicaTelegramBotSelect = async (
    event: MouseEvent,
    sessionId: string,
    botId: string,
    epoch: number,
  ) => {
    event.stopPropagation();
    const menu = activeReplicaMenu();
    const choices = replicaTelegramBotMenu();
    const session = sessionsStore.sessions.find((candidate) => candidate.id === sessionId);
    if (
      currentMenuEpoch() !== epoch ||
      menu?.sessionId !== sessionId ||
      choices?.epoch !== epoch ||
      choices.sessionId !== sessionId ||
      !session ||
      !isSessionLive(session) ||
      (bridgesStore.getBridge(sessionId) ?? null) !== null
    ) {
      return;
    }

    const targetSessionId = sessionId;
    const targetBotId = botId;
    closeReplicaCtxMenu();
    const currentSession = sessionsStore.sessions.find(
      (candidate) => candidate.id === targetSessionId,
    );
    if (!currentSession || !isSessionLive(currentSession)) return;
    await TelegramAPI.attach(targetSessionId, targetBotId);
  };

  const renderReplicaTelegramBotChoice = (
    choices: Accessor<{ epoch: number; sessionId: string }>,
    bot: TelegramBotConfig,
  ) => (
    <button
      data-ac-testid={`replica.${choices().sessionId}.menu.telegram.bot.${bot.id}`}
      class="session-context-option"
      onClick={(event) =>
        void handleReplicaTelegramBotSelect(event, choices().sessionId, bot.id, choices().epoch)
      }
    >
      <span class="session-context-option-icon" aria-hidden="true">
        <span class="settings-color-dot" style={{ background: bot.color }} />
      </span>{" "}
      {bot.label}
    </button>
  );

  const handleReplicaContextClose = (event: MouseEvent, sessionId: string) => {
    event.stopPropagation();
    if (activeReplicaMenu()?.sessionId !== sessionId) return;
    const targetSessionId = sessionId;
    closeReplicaCtxMenu();
    const session = sessionsStore.sessions.find(
      (candidate) => candidate.id === targetSessionId,
    );
    if (session) void requestCoordinatorClose(session);
  };

  const handleReplicaResetCleanClose = (
    event: MouseEvent,
    sessionId: string,
    wgPath: string,
  ) => {
    event.stopPropagation();
    if (activeReplicaMenu()?.sessionId !== sessionId) return;
    const targetId = sessionId;
    closeReplicaCtxMenu();
    const session = sessionsStore.sessions.find((candidate) => candidate.id === targetId);
    if (session) void requestCoordinatorResetCleanClose(session, wgPath);
  };

  const handleInactiveReplicaResetCleanClose = (
    event: MouseEvent,
    wg: AcWorkgroup,
    replica: AcAgentReplica,
  ) => {
    event.stopPropagation();
    const menu = inactiveReplicaMenu();
    if (!menu || menu.wg.path !== wg.path || menu.replica.path !== replica.path) return;
    closeReplicaCtxMenu();
    if (!replica.isCoordinator) return;
    void requestInactiveCoordinatorResetCleanClose({
      replicaPath: replica.path,
      workgroupPath: wg.path,
      name: replicaSessionName(wg, replica),
      isCoordinator: replica.isCoordinator,
    });
  };

  return {
    startCoManagedMenu,
    activeReplicaMenu,
    activeReplicaMenuSession,
    activeReplicaMenuBridge,
    restartReplicaSession,
    handleReplicaContextClose,
    handleReplicaResetCleanClose,
    handleInactiveReplicaResetCleanClose,
    isResetCleanCloseInFlight,
    isInactiveResetCleanCloseInFlight,
    toggleReplicaDetach,
    handleReplicaTelegramAction,
    renderReplicaTelegramBotChoice,
    renderCoManagedMenuItem,
    inactiveReplicaMenu,
  };
}

export type ReplicaActions = ReturnType<typeof createReplicaActions>;
