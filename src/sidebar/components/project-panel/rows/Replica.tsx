import { For, Show, createEffect, createMemo } from "solid-js";
import type { AcWorkgroup, AcAgentReplica, Session } from "../../../../shared/types";
import { quotaChipAttrs } from "../../agent-quota";
import BlockedMenuIcon from "../../BlockedMenuIcon";
import RaiseHandIcon from "../../RaiseHandIcon";
import {
  effectiveAutoClosedAt,
  effectiveLastUserMessageAt,
  effectiveManuallyClosedAt,
} from "../../../stores/replica-volatile";
import { remoteActivityStore } from "../../../stores/remote-activity";
import { sessionsStore } from "../../../stores/sessions";
import { unleashedReplicasStore } from "../../../stores/unleashed-replicas";
import { bridgesStore } from "../../../stores/bridges";
import { settingsStore } from "../../../../shared/stores/settings";
import { voiceRecorder } from "../../../../shared/voice-recorder";
import {
  orphanNoticeKey,
  profileDisplayLabel,
  sessionOrphanNotice,
  sessionTierBadge,
} from "../../../../shared/profile-utils";
import { clockStore } from "../../../stores/clock";
import { coordinatorIdleBadge } from "../../../../shared/coordinator-badge";
import { COORD_IDLE_CLASS } from "../../coordinator-badge-class";
import ProfileOutdatedBadge from "../../ProfileOutdatedBadge";
import OrphanNotice from "../../OrphanNotice";
import ContextBadge from "../../ContextBadge";
import { contextBadgeConfigured } from "../../session-context";
import { LockIcon } from "../../AgentPickerModal";
import { TelegramIcon } from "../../TelegramIcon";
import {
  automationIdPart,
  formatReplicaRepoBadgeLabel,
  formatReplicaRepoBadgeTitle,
} from "../../replica-repo-badges";
import { replicaDotClass } from "../../replica-dot";
import { RowKeyProxy, onRowKey } from "../../RowKeyProxy";
import { idleTitle, RoomQuestions } from "../../ReplicaBadges";
import {
  configuredReplicaRepoBadgesLive,
  findReplicaSession as replicaSession,
  isReplicaWorking,
  replicaCiRunning,
  roomIsActive,
} from "../../room-session";
import {
  selectionLockChipTitle,
  isSessionLive,
  remoteActivityClasses,
  SidebarTaskLabel,
} from "./Identity";

type ReplicaLabel = (session: Session | undefined, replica: AcAgentReplica) => string | null;

interface ReplicaActions {
  proj: { path: string };
  resolveReplicaAgentLabel: ReplicaLabel;
  resolveReplicaAgentId: ReplicaLabel;
  resolveReplicaProfileBadge: ReplicaLabel;
  handleReplicaClick: (replica: AcAgentReplica, wg: AcWorkgroup) => void;
  handleReplicaContextMenu: (
    e: MouseEvent,
    s: Session,
    wg: AcWorkgroup,
    replica: AcAgentReplica,
  ) => void;
  handleReplicaInactiveContextMenu: (
    e: MouseEvent,
    wg: AcWorkgroup,
    replica: AcAgentReplica,
  ) => void;
  restartReplicaSession: (id: string) => void;
}

export function createReplicaRenderer({
  proj,
  resolveReplicaAgentLabel,
  resolveReplicaAgentId,
  resolveReplicaProfileBadge,
  handleReplicaClick,
  handleReplicaContextMenu,
  handleReplicaInactiveContextMenu,
  restartReplicaSession,
}: ReplicaActions) {
  return function renderReplicaItem(
    replica: AcAgentReplica,
    wg: AcWorkgroup,
    extraBadge?: string,
    runningPeers?: () => AcAgentReplica[],
    taskTitle?: string | null,
    rowContext = "workgroups",
  ) {
    const session = () => replicaSession(wg, replica);
    const isComanaged = () => {
      const s = session();
      return s ? (sessionsStore.comanagedBySessionId[s.id] ?? false) : false;
    };
    // The real activity class; Co-managed capture is an additive ring.
    const dotClass = () => replicaDotClass(wg, replica);
    const isCoord = () => replica.isCoordinator;
    const communication = createMemo(() => session()?.communication ?? null);
    const showRaiseHand = createMemo(
      () =>
        isCoord() &&
        !!taskTitle &&
        communication()?.kind === "raiseHand" &&
        communication()?.visible === true,
    );
    const showBlockedMenu = createMemo(
      () => communication()?.kind === "blockedMenu" && communication()?.visible === true,
    );
    // No gate, like blockedMenu: every replica row shows the text.
    const showCoManaged = createMemo(
      () =>
        communication()?.kind === "coManaged" &&
        communication()?.visible === true &&
        !!communication()?.message,
    );
    const repoBadges = createMemo(() => {
      const s = session();
      return s && s.gitRepos.length > 0
        ? s.gitRepos
        : configuredReplicaRepoBadgesLive(replica, wg);
    });
    // CI running on this orchestrator row's repo is work the room is
    // waiting on, so the row takes the existing wash while its chip carries
    // `ci-running`. It reads the SAME published entry the chip class reads
    // (`remoteActivityClasses`) and the SAME badge list the chip <For>
    // renders, so the chip and the row cannot disagree.
    // Non-orchestrator rows are excluded here, not at the chip.
    // CI now DOES reach the group-rail counter, dot and tooltip and
    // the `.ac-wg-subgroup.working` class, all through `roomIsActive`.
    // The body below delegates to `replicaCiRunning`, the one shared CI
    // definition those surfaces read, so no surface can hold its own.
    // Room ordering still reads no working predicate at all: it sorts on
    // `lastActivityBySessionId` only (a CI-stop stamp is added there too).
    const orchestratorCiRunning = () => replicaCiRunning(wg, replica);
    // The quick-access panel answers "is anyone in this room
    // working, or is its repo running CI", so an orchestrator row there
    // tints when ANY agent in its room is working, the orchestrator
    // included. Every other render site (rowContext "workgroups" and
    // "selected", both inside .ac-wg-subgroup) keeps the per-row meaning:
    // own session only, plus CI. Do not collapse this branch.
    // The CI term is added on BOTH branches, so an orchestrator can
    // no longer be tinted in the room tree and untinted in the Orchestrators
    // strip in the same frame.
    const rowIsWorking = () =>
      rowContext === "quick"
        ? roomIsActive(proj.path, wg)
        : isReplicaWorking(wg, replica) || orchestratorCiRunning();
    const idleBadge = createMemo(() =>
      isCoord()
        ? coordinatorIdleBadge(
            effectiveLastUserMessageAt(replica),
            clockStore.nowMs,
            settingsStore.current,
          )
        : null,
    );
    const autoClosed = createMemo(
      () => isCoord() && !!effectiveAutoClosedAt(replica) && !isSessionLive(session()),
    );
    const manuallyClosed = createMemo(
      () => isCoord() && !!effectiveManuallyClosedAt(replica) && !isSessionLive(session()),
    );
    const idleBadgeTitle = () => idleTitle(!!settingsStore.current?.coordinatorAutoCloseEnabled);
    const rowTestId = () =>
      `replica.row.${automationIdPart(rowContext)}.${automationIdPart(replica.path)}`;
    const communicationSlotTestId = () => `${rowTestId()}.communicationSlot`;
    const rowKey = () => `${automationIdPart(rowContext)}.${automationIdPart(replica.path)}`;
    const badgesTestId = () => `replica.badges.${rowKey()}`;
    const repoBadgeTestId = (label: string, index: number) =>
      `replica.repoBadge.${rowKey()}.${index}.${automationIdPart(label)}`;
    const tierBadgeTestId = () => `replica.tierBadge.${rowKey()}`;
    const lockChipTestId = () => `replica.lockChip.${rowKey()}`;
    // The chip is icon-only, so its tooltip and its accessible name
    // come from the same accessor; the glyph itself is aria-hidden.
    const lockChipLabel = () => selectionLockChipTitle(replica, settingsStore.current);
    const liveAgentLabel = () => resolveReplicaAgentLabel(session(), replica);
    const profileBadge = () => resolveReplicaProfileBadge(session(), replica);
    // A dormant row has no session, so it can never carry a tier.
    const tierBadge = () => {
      const s = session();
      return s ? sessionTierBadge(s) : null;
    };
    // Same rule: a dormant row has no session, so no notice. The
    // key reads the session's fields, not replica.path, so one agent has
    // one key on both surfaces.
    const orphanNotice = () => {
      const s = session();
      if (!s) return null;
      const key = orphanNoticeKey(s);
      if (!key || sessionsStore.orphanNoticeDismissedByAgentKey[key]) return null;
      const notice = sessionOrphanNotice(s);
      return notice ? { text: notice.text, key } : null;
    };
    const orphanNoticeTestId = () => `replica.orphanNotice.${rowKey()}`;
    const ctxVisible = () =>
      contextBadgeConfigured(settingsStore.current?.agents, session()?.agentId);
    const ctxPercent = () => {
      const s = session();
      return s ? sessionsStore.contextPercentBySessionId[s.id] : undefined;
    };
    const historyScope = () => {
      const s = session();
      return s && !s.isRootAgent ? { projectPath: proj.path, runtimeSessionId: s.id } : undefined;
    };
    // Keyed by AGENT id, so a replica with no live session shows the value
    // of its configured agent's command, and two rooms of one agent agree.
    const quotaUsed = () => {
      const agentId = resolveReplicaAgentId(session(), replica);
      return agentId ? sessionsStore.weeklyQuotaUsedByAgentId[agentId] : undefined;
    };
    const profileBadgeTitle = () => {
      const s = session();
      const cfg = settingsStore.current?.codingAgentProfiles;
      if (!cfg) return undefined;
      if (s) {
        const letter = s.effectiveProfile || s.requestedProfile;
        if (!letter) return undefined;
        return profileDisplayLabel(cfg, settingsStore.current?.agents ?? [], s.agentId, letter);
      }
      const letter = replica.currentProfile;
      if (!letter) return undefined;
      const agentId = replica.currentCodingAgentId ?? replica.preferredAgentId;
      return profileDisplayLabel(cfg, settingsStore.current?.agents ?? [], agentId, letter);
    };
    const isLive = () => isSessionLive(session());
    createEffect(() => {
      const current = session();
      if (current && !isSessionLive(current)) {
        voiceRecorder.revokeSession(current.id);
      }
    });
    const bridge = () => {
      const s = session();
      return s ? bridgesStore.getBridge(s.id) : undefined;
    };
    const isRecording = () => {
      const s = session();
      return s ? voiceRecorder.recordingSessionId() === s.id : false;
    };

    const handleCancelRecording = (e: MouseEvent) => {
      e.stopPropagation();
      voiceRecorder.cancel();
    };

    return (
      <div
        class="replica-item"
        role="none"
        classList={{
          active: session()?.id === sessionsStore.activeId,
          working: rowIsWorking(),
          unleashed: unleashedReplicasStore.isUnleashed(replica),
        }}
        data-ac-testid={rowTestId()}
        onClick={() => handleReplicaClick(replica, wg)}
        onKeyDown={onRowKey(() => void handleReplicaClick(replica, wg))}
        onContextMenu={(e) => {
          const s = session();
          if (s) {
            handleReplicaContextMenu(e, s, wg, replica);
          } else {
            handleReplicaInactiveContextMenu(e, wg, replica);
          }
        }}
        title={replica.path}
      >
        <RowKeyProxy label={replica.name} />
        <RoomQuestions path={replica.path} coord={isCoord()} />
        <div
          class={`session-item-status ${dotClass()}${isComanaged() ? " comanaged" : ""}`}
          data-ac-comanaged={isComanaged() ? "true" : "false"}
          title={isComanaged() ? "Co-managed" : undefined}
        />
        <div class="replica-item-info">
          <Show when={taskTitle}>
            <div class="coord-task-line">
              <SidebarTaskLabel class="coord-task-title" text={taskTitle ?? ""} />
              <Show when={showRaiseHand()}>
                <span
                  class="coord-communication-slot"
                  data-kind="raiseHand"
                  data-ac-testid={communicationSlotTestId()}
                  title="Raised hand"
                  aria-label="Raised hand"
                >
                  <RaiseHandIcon class="coord-communication-icon" />
                </span>
              </Show>
            </div>
          </Show>
          <div class="ac-discovery-badges" data-ac-testid={badgesTestId()}>
            <Show when={showBlockedMenu()}>
              <span
                class="coord-communication-slot coord-communication-slot--blocked-menu"
                data-kind="blockedMenu"
                data-ac-testid={communicationSlotTestId()}
                title={communication()?.message ?? "Interactive menu requires user input"}
                aria-label="Interactive menu requires user input"
              >
                <BlockedMenuIcon class="coord-communication-icon" />
              </span>
            </Show>
            <Show when={showCoManaged()}>
              <span
                class="coord-communication-slot coord-communication-slot--co-managed"
                data-kind="coManaged"
                data-ac-testid={`${communicationSlotTestId()}.coManaged`}
                title={communication()?.message ?? undefined}
              >
                {communication()?.message}
              </span>
            </Show>
            {/* #592 - drift indicator for a WG replica session. Mirrors the
              SessionItem badge: the backend marks profileOutdated in
              list_sessions when the loaded cell != current config; clicking
              relaunches via the existing replica restart (re-stamps the hash
              and clears the flag). stopPropagation keeps the row from
              selecting the session under the click. */}
            <Show when={session()?.profileOutdated}>
              <ProfileOutdatedBadge
                testId={`replica.outdated.${rowKey()}`}
                onReload={() => {
                  const s = session();
                  if (s) void restartReplicaSession(s.id);
                }}
              />
            </Show>
            {/* The mutually exclusive trio, positions 2, 3 and 4 of this
              strip. AUTO-CLOSED and MANUALLY-CLOSED lead it and the coordinator idle
              (minutes) badge now trails them; before, the idle badge led the whole
              row. The XOR gate is unchanged: at most one of the three ever renders,
              and the three stay contiguous, so a closed pill and the counter can never
              appear together. They no longer lead the strip: the blocked-menu alert slot
              and the drift badge come first. */}
            <Show when={autoClosed() && !manuallyClosed()}>
              <span
                class="ac-discovery-badge coord-autoclosed"
                title="This team was auto-closed after inactivity. Reopen it to clear."
              >
                AUTO-CLOSED
              </span>
            </Show>
            {/* MANUALLY-CLOSED pill: same coord-autoclosed style as
              AUTO-CLOSED (pixel-identical, only the label differs). Manual
              wins the XOR — the AUTO-CLOSED gate above is `&& !manuallyClosed()`. */}
            <Show when={manuallyClosed()}>
              <span
                class="ac-discovery-badge coord-autoclosed"
                title="This team's orchestrator was closed manually. Reopen it to clear."
              >
                MANUALLY-CLOSED
              </span>
            </Show>
            <Show when={!autoClosed() && !manuallyClosed() && idleBadge()}>
              {(b) => (
                <span
                  class={`ac-discovery-badge coord-idle ${COORD_IDLE_CLASS[b().level]}`}
                  title={idleBadgeTitle()}
                >
                  {b().label}
                </span>
              )}
            </Show>
            <span
              class="agent-name-chip"
              title={
                replica.originProject ? `${replica.name}@${replica.originProject}` : replica.name
              }
            >
              {replica.name}
            </span>
            <Show when={isCoord()}>
              <span class="ac-discovery-badge coord">orchestrator</span>
            </Show>
            <Show when={liveAgentLabel()}>
              <span {...quotaChipAttrs(liveAgentLabel() as string, quotaUsed())}>
                {liveAgentLabel()}
              </span>
            </Show>
            <Show when={profileBadge()}>
              {(badge) => (
                <span class="profile-badge" title={profileBadgeTitle()}>
                  {badge()}
                </span>
              )}
            </Show>
            <Show when={tierBadge()}>
              {(tier) => (
                <span
                  class="profile-badge profile-badge--tier"
                  title={tier().title}
                  data-ac-testid={tierBadgeTestId()}
                >
                  {tier().text}
                </span>
              )}
            </Show>
            {/* Lock chip for a locked replica; icon-only.
              Only an established `locked` state renders it, so an unknown
              or invalid state is never drawn as unlocked. The same helper
              covers every renderReplicaItem call site (workgroups,
              selected, quick). */}
            <Show when={replica.selectionState === "locked"}>
              <span
                class="selection-lock-chip"
                role="img"
                aria-label={lockChipLabel()}
                title={lockChipLabel()}
                data-ac-testid={lockChipTestId()}
              >
                <LockIcon />
              </span>
            </Show>
            <Show when={ctxVisible()}>
              <ContextBadge
                percent={ctxPercent()}
                historyScope={historyScope()}
                colorSessions={settingsStore.current?.contextHistoryColorSessions}
                testId={`replica.contextBadge.${rowKey()}`}
              />
            </Show>
            <Show when={extraBadge}>
              <span class="ac-discovery-badge team">{extraBadge}</span>
            </Show>
            <Show when={isCoord() && repoBadges().length > 0}>
              <For each={repoBadges()}>
                {(repo, index) => (
                  <span
                    class={
                      `ac-discovery-badge branch${repo.dirty === true ? " dirty" : ""}`
                      + remoteActivityClasses(repo.sourcePath)
                    }
                    title={formatReplicaRepoBadgeTitle(
                      repo,
                      remoteActivityStore.forPath(repo.sourcePath),
                    )}
                    data-ac-testid={repoBadgeTestId(repo.label, index())}
                  >
                    {formatReplicaRepoBadgeLabel(repo)}
                  </span>
                )}
              </For>
            </Show>
            <Show when={runningPeers && runningPeers()!.length > 0}>
              <For each={runningPeers!()}>
                {(peer) => (
                  <span
                    class="ac-discovery-badge running-peer"
                    title={`${wg.name}/${peer.name} is running`}
                  >
                    {peer.name}
                  </span>
                )}
              </For>
            </Show>
          </div>
          <Show when={orphanNotice()}>
            {(notice) => (
              <OrphanNotice
                text={notice().text}
                onDismiss={() => sessionsStore.dismissOrphanNotice(notice().key)}
                testId={orphanNoticeTestId()}
              />
            )}
          </Show>
        </div>
        <Show when={isLive()}>
          <Show when={isRecording()}>
            <button
              data-ac-testid={`replica.micCancel.${rowKey()}`}
              class="session-item-mic-cancel"
              onClick={handleCancelRecording}
              title="Cancel recording"
            >
              &#x2715;
            </button>
          </Show>
          <Show when={bridge()}>
            <span
              class="session-item-bridge-icon"
              style={{ color: bridge()!.color }}
              title={`Telegram: ${bridge()!.botLabel}`}
            >
              <TelegramIcon />
            </span>
          </Show>
        </Show>
      </div>
    );
  };
}
