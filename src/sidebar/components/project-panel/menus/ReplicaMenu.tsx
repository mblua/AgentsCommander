import { For, Show } from "solid-js";
import { Portal } from "solid-js/web";
import type {
  AcWorkgroup,
  AcAgentReplica,
  SessionRepo,
} from "../../../../shared/types";
import { sessionsStore } from "../../../stores/sessions";
import ReplicaSessionActions from "../../ReplicaSessionActions";
import { UnleashInitItem } from "../../UnleashInit";
import { TelegramIcon } from "../../TelegramIcon";
import DetachIcon from "../../DetachIcon";
import ReattachIcon from "../../ReattachIcon";
import { automationIdPart } from "../../replica-repo-badges";
import { replicaMatrixFolder } from "../../replica-matrix-folder";
import {
  replicaRepoMenuEntries,
  isSessionLive,
  MatrixFolderIcon,
  taskCleanDisabled,
} from "../rows/Identity";
import type { ReplicaPosition } from "./MenuPosition";
import type { ReplicaActions } from "./ReplicaActions";
import type { TaskTitle } from "../header/TaskTitle";
import type { JSX } from "solid-js";

interface ReplicaMenuProps {
  actions: Omit<ReplicaActions, "startCoManagedMenu">;
  title: Omit<TaskTitle, "resetTitleEditState">;
  position: ReplicaPosition;
  setReplicaCodingAgentTarget: (value: { sessionId: string; sessionName: string }) => void;
  openReplicaFolder: (path: string) => Promise<void>;
  openMatrixFolder: (path: string) => Promise<void>;
  restartReplicaSessionCore: (
    sessionId: string,
    agentId?: string,
    requestedProfile?: string | null,
  ) => Promise<void>;
  setInactiveCodingAgentTarget: (value: {
    projectPath: string;
    wgPath: string;
    replicaPath: string;
  }) => void;
  proj: { path: string };
  renderAddToGroupItem: (wg: AcWorkgroup, replica: AcAgentReplica) => JSX.Element;
  renderRepoMenuEntries: (
    repos: () => SessionRepo[],
    testIdPrefix: () => string,
  ) => JSX.Element;
}

export function renderReplicaMenu({
  setReplicaCodingAgentTarget,
  openReplicaFolder,
  openMatrixFolder,
  restartReplicaSessionCore,
  setInactiveCodingAgentTarget,
  proj,
  renderAddToGroupItem,
  renderRepoMenuEntries,
  position,
  actions,
  title,
}: ReplicaMenuProps) {
  const {
    haloOrigin,
    haloBox,
    replicaCtxMenu,
    setReplicaMenuElement,
    cancelReplicaCtxMenuClose,
    scheduleRepoFlyoutClose,
    scheduleReplicaCtxMenuClose,
    replicaTelegramBotMenu,
    currentMenuEpoch,
    closeReplicaCtxMenu,
  } = position;
  const {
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
  } = actions;
  const {
    titleEdit,
    startReplicaTitleEdit,
    renderReplicaTaskTitleEditor,
    titleError,
    clearReplicaTaskTitle,
  } = title;

  return (
    <>
      {/* Decorative halo around the exact row that opened the replica
          menu; keyed by opening so tracking only restyles the same node. */}
      <Show when={haloOrigin()} keyed>
        {(_origin) => (
          <Portal>
            <Show when={haloBox()}>
              <div
                class="replica-menu-halo-clip"
                aria-hidden="true"
                style={{
                  left: `${haloBox()!.clip.left}px`,
                  top: `${haloBox()!.clip.top}px`,
                  width: `${haloBox()!.clip.width}px`,
                  height: `${haloBox()!.clip.height}px`,
                }}
              >
                <div
                  class="replica-menu-halo"
                  style={{
                    left: `${haloBox()!.row.left}px`,
                    top: `${haloBox()!.row.top}px`,
                    width: `${haloBox()!.row.width}px`,
                    height: `${haloBox()!.row.height}px`,
                  }}
                />
              </div>
            </Show>
          </Portal>
        )}
      </Show>

      {/* Replica context menu — full menu for green/live AND red/exited
          (red adds the broom); gray (no session) gets Coding Agent + broom */}
      {replicaCtxMenu() && (
        <Portal>
          <div
            class="session-context-menu"
            role="none"
            ref={setReplicaMenuElement}
            style={{ left: `${replicaCtxMenu()!.x}px`, top: `${replicaCtxMenu()!.y}px` }}
            onClick={(e) => e.stopPropagation()}
            onMouseEnter={cancelReplicaCtxMenuClose}
            onMouseLeave={() => {
              scheduleRepoFlyoutClose();
              // The editor keeps the menu open while the user is
              // interacting with it (mirrors the groupErrorPinned guard
              // inside scheduleReplicaCtxMenuClose).
              if (titleEdit()) {
                cancelReplicaCtxMenuClose();
                return;
              }
              scheduleReplicaCtxMenuClose();
            }}
          >
            <Show when={activeReplicaMenu()}>
              {(menu) => {
                const broomDisabled = () => taskCleanDisabled(menu().wg.path);
                const broomTitle = () =>
                  broomDisabled() ? "Nothing to clear" : "Clear task title";
                const matrixFolder = () => replicaMatrixFolder(menu().replica);
                const repoEntries = () => replicaRepoMenuEntries(menu().wg, menu().replica);
                const liveTelegramSession = () => {
                  const session = activeReplicaMenuSession();
                  return session && isSessionLive(session) ? session : null;
                };
                const telegramBridge = () => activeReplicaMenuBridge();
                const telegramChoices = () => {
                  const choices = replicaTelegramBotMenu();
                  const session = liveTelegramSession();
                  const currentMenu = activeReplicaMenu();
                  if (
                    choices?.epoch !== currentMenuEpoch() ||
                    choices.sessionId !== menu().sessionId ||
                    currentMenu?.sessionId !== choices.sessionId ||
                    !session ||
                    telegramBridge()
                  ) {
                    return null;
                  }
                  return choices;
                };
                return (
                  <>
                    <button
                      data-ac-testid={`replica.${menu().sessionId}.menu.restart`}
                      class="session-context-option context-option-danger"
                      onClick={async () => {
                        await restartReplicaSession(menu().sessionId);
                      }}
                    >
                      <span class="session-context-option-icon" aria-hidden="true">
                        &#x21BA;
                      </span>{" "}
                      Restart Session
                    </button>
                    <button
                      class="session-context-option"
                      data-ac-testid={`replica.${menu().sessionId}.menu.coding-agent`}
                      data-ac-role="menuitem"
                      onClick={() => {
                        const sessionId = menu().sessionId;
                        const sessionName = menu().sessionName;
                        closeReplicaCtxMenu();
                        setReplicaCodingAgentTarget({ sessionId, sessionName });
                      }}
                    >
                      <span class="session-context-option-icon" aria-hidden="true">
                        &#x1F916;
                      </span>{" "}
                      Coding Agent
                    </button>
                    <Show
                      when={
                        menu().replica.isCoordinator &&
                        !!activeReplicaMenuSession()?.isCoordinator &&
                        !activeReplicaMenuSession()!.isRootAgent
                      }
                    >
                      <button
                        data-ac-testid={`replica.${menu().sessionId}.menu.resetCleanClose`}
                        data-ac-role="menuitem"
                        class="session-context-option context-option-danger"
                        classList={{
                          "context-option-disabled": isResetCleanCloseInFlight(menu().sessionId),
                        }}
                        disabled={isResetCleanCloseInFlight(menu().sessionId)}
                        title="Reset conversation for next open, clean TASK.md, and close session"
                        onClick={(event) =>
                          handleReplicaResetCleanClose(event, menu().sessionId, menu().wg.path)
                        }
                      >
                        <span class="session-context-option-icon" aria-hidden="true">
                          &#x21BA;
                        </span>{" "}
                        Reset - Clean - Close
                      </button>
                    </Show>
                    <button
                      data-ac-testid={`replica.${menu().sessionId}.menu.openFolder`}
                      class="session-context-option"
                      title={menu().replica.path}
                      onClick={() => void openReplicaFolder(menu().replica.path)}
                    >
                      <span class="session-context-option-icon" aria-hidden="true">
                        &#x1F4C2;
                      </span>{" "}
                      Open Replica's Folder
                    </button>
                    {renderRepoMenuEntries(
                      repoEntries,
                      () => `replica.${menu().sessionId}.menu.repo`,
                    )}
                    <Show when={matrixFolder()}>
                      {(path) => (
                        <button
                          data-ac-testid={`replica.${menu().sessionId}.menu.matrixFolder`}
                          class="session-context-option"
                          title={path()}
                          onClick={() => void openMatrixFolder(path())}
                        >
                          <span class="session-context-option-icon" aria-hidden="true">
                            <MatrixFolderIcon />
                          </span>{" "}
                          Open Matrix folder
                        </button>
                      )}
                    </Show>
                    <Show when={activeReplicaMenuSession()}>
                      {(session) => (
                        <ReplicaSessionActions
                          session={session()}
                          replica={menu().replica}
                          close={closeReplicaCtxMenu}
                          closeSession={handleReplicaContextClose}
                          restart={restartReplicaSessionCore}
                        />
                      )}
                    </Show>
                    <div class="context-separator" />
                    <button
                      data-ac-testid={`replica.${menu().sessionId}.menu.detachToggle`}
                      class="session-context-option"
                      onClick={() => toggleReplicaDetach(menu().sessionId)}
                    >
                      {/* The same icon pair the session row's detach button uses. */}
                      <span class="session-context-option-icon" aria-hidden="true">
                        {sessionsStore.isDetached(menu().sessionId) ? (
                          <ReattachIcon class="session-context-detach-icon" />
                        ) : (
                          <DetachIcon class="session-context-detach-icon" />
                        )}
                      </span>{" "}
                      {sessionsStore.isDetached(menu().sessionId)
                        ? "Re-attach session"
                        : "Detach session"}
                    </button>
                    <Show when={liveTelegramSession()}>
                      <button
                        data-ac-testid={`replica.${menu().sessionId}.menu.telegram`}
                        class="session-context-option"
                        onClick={(event) =>
                          void handleReplicaTelegramAction(event, menu().sessionId)
                        }
                      >
                        <span
                          class="session-context-option-icon"
                          aria-hidden="true"
                          style={
                            telegramBridge()
                              ? { color: telegramBridge()!.color }
                              : { color: "#0088cc" }
                          }
                        >
                          <TelegramIcon />
                        </span>{" "}
                        {telegramBridge() ? "Detach Telegram" : "Attach Telegram"}
                      </button>
                    </Show>
                    <Show when={telegramChoices()}>
                      {(choices) => (
                        <For each={choices().bots}>
                          {(bot) => renderReplicaTelegramBotChoice(choices, bot)}
                        </For>
                      )}
                    </Show>
                    {renderAddToGroupItem(menu().wg, menu().replica)}
                    <div class="context-separator" />
                    <button
                      data-ac-testid={`replica.${menu().sessionId}.menu.editTaskTitle`}
                      class="session-context-option"
                      title="Edit TASK title"
                      onClick={(e) => {
                        e.stopPropagation();
                        void startReplicaTitleEdit(menu().wg);
                      }}
                    >
                      <span
                        class="session-context-option-icon session-context-task-icon"
                        aria-hidden="true"
                      >
                        &#x270E;
                      </span>{" "}
                      Edit TASK title
                    </button>
                    <Show when={titleEdit() && titleEdit()!.wgPath === menu().wg.path}>
                      {renderReplicaTaskTitleEditor({
                        testIdPrefix: () => `replica.${menu().sessionId}.menu`,
                      })}
                    </Show>
                    <Show when={titleError()}>
                      <div class="session-context-title-error">{titleError()}</div>
                    </Show>
                    <button
                      data-ac-testid={`replica.${menu().sessionId}.menu.clearTaskTitle`}
                      class="session-context-option"
                      classList={{ "context-option-disabled": broomDisabled() }}
                      disabled={broomDisabled()}
                      title={broomTitle()}
                      onClick={() => void clearReplicaTaskTitle(menu().wg)}
                    >
                      <span class="session-context-option-icon" aria-hidden="true">
                        &#x1F9F9;
                      </span>{" "}
                      Clear task title
                    </button>
                    {renderCoManagedMenuItem("active", menu)}
                  </>
                );
              }}
            </Show>
            <Show when={inactiveReplicaMenu()}>
              {(menu) => {
                const broomDisabled = () => taskCleanDisabled(menu().wg.path);
                const broomTitle = () =>
                  broomDisabled() ? "Nothing to clear" : "Clear task title";
                const matrixFolder = () => replicaMatrixFolder(menu().replica);
                const repoEntries = () => replicaRepoMenuEntries(menu().wg, menu().replica);
                const inactiveId = (leaf: string) =>
                  `replica.inactive.${automationIdPart(menu().replica.path)}.menu.${leaf}`;
                return (
                  <>
                    <button
                      class="session-context-option"
                      data-ac-testid={inactiveId("coding-agent")}
                      data-ac-role="menuitem"
                      onClick={() => {
                        const wg = menu().wg;
                        const replica = menu().replica;
                        closeReplicaCtxMenu();
                        setInactiveCodingAgentTarget({
                          projectPath: proj.path,
                          wgPath: wg.path,
                          replicaPath: replica.path,
                        });
                      }}
                    >
                      <span class="session-context-option-icon" aria-hidden="true">
                        &#x1F916;
                      </span>{" "}
                      Coding Agent
                    </button>
                    <Show when={menu().replica.isCoordinator}>
                      <button
                        data-ac-testid={inactiveId("resetCleanClose")}
                        data-ac-role="menuitem"
                        class="session-context-option context-option-danger"
                        classList={{
                          "context-option-disabled": isInactiveResetCleanCloseInFlight(
                            menu().replica.path,
                          ),
                        }}
                        disabled={isInactiveResetCleanCloseInFlight(menu().replica.path)}
                        title={
                          "Reset conversation for next open, clean TASK.md, " +
                          "and close any live team sessions"
                        }
                        onClick={(event) =>
                          handleInactiveReplicaResetCleanClose(
                            event,
                            menu().wg,
                            menu().replica,
                          )
                        }
                      >
                        <span class="session-context-option-icon" aria-hidden="true">
                          &#x21BA;
                        </span>{" "}
                        Reset - Clean - Close
                      </button>
                    </Show>
                    <button
                      data-ac-testid={inactiveId("openFolder")}
                      class="session-context-option"
                      title={menu().replica.path}
                      onClick={() => void openReplicaFolder(menu().replica.path)}
                    >
                      <span class="session-context-option-icon" aria-hidden="true">
                        &#x1F4C2;
                      </span>{" "}
                      Open Replica's Folder
                    </button>
                    {renderRepoMenuEntries(repoEntries, () => inactiveId("repo"))}
                    <Show when={matrixFolder()}>
                      {(path) => (
                        <button
                          data-ac-testid={inactiveId("matrixFolder")}
                          class="session-context-option"
                          title={path()}
                          onClick={() => void openMatrixFolder(path())}
                        >
                          <span class="session-context-option-icon" aria-hidden="true">
                            <MatrixFolderIcon />
                          </span>{" "}
                          Open Matrix folder
                        </button>
                      )}
                    </Show>
                    {renderAddToGroupItem(menu().wg, menu().replica)}
                    <button
                      data-ac-testid={inactiveId("editTaskTitle")}
                      class="session-context-option"
                      title="Edit TASK title"
                      onClick={(e) => {
                        e.stopPropagation();
                        void startReplicaTitleEdit(menu().wg);
                      }}
                    >
                      <span
                        class="session-context-option-icon session-context-task-icon"
                        aria-hidden="true"
                      >
                        &#x270E;
                      </span>{" "}
                      Edit TASK title
                    </button>
                    <Show when={titleEdit() && titleEdit()!.wgPath === menu().wg.path}>
                      {renderReplicaTaskTitleEditor({
                        testIdPrefix: () =>
                          `replica.inactive.${automationIdPart(menu().replica.path)}.menu`,
                      })}
                    </Show>
                    <Show when={titleError()}>
                      <div class="session-context-title-error">{titleError()}</div>
                    </Show>
                    <button
                      data-ac-testid={inactiveId("clearTaskTitle")}
                      class="session-context-option"
                      classList={{ "context-option-disabled": broomDisabled() }}
                      disabled={broomDisabled()}
                      title={broomTitle()}
                      onClick={() => void clearReplicaTaskTitle(menu().wg)}
                    >
                      <span class="session-context-option-icon" aria-hidden="true">
                        &#x1F9F9;
                      </span>{" "}
                      Clear task title
                    </button>
                    {renderCoManagedMenuItem("inactive", menu)}
                    <UnleashInitItem
                      projectPath={proj.path}
                      roomPath={menu().wg.path}
                      replica={menu().replica}
                      close={closeReplicaCtxMenu}
                    />
                  </>
                );
              }}
            </Show>
          </div>
        </Portal>
      )}
    </>
  );
}
