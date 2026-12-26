import { Accessor, For, Show } from "solid-js";
import { Portal } from "solid-js/web";
import type {
  AcWorkgroup,
  AcAgentReplica,
  WorkgroupGroupsConfig,
} from "../../../../shared/types";
import { focusOnMount } from "../../../../shared/focus-on-mount";
import UserPlusIcon from "../../UserPlusIcon";
import { automationIdPart } from "../../replica-repo-badges";
import { findReplicaSession as replicaSession } from "../../room-session";
import {
  DEFAULT_NON_STOP_NAME,
  compileGroupRegex,
  type compileWorkgroupGroups,
  groupMatchesWorkgroup,
  nonStopMatchesWorkgroup,
  removeExactGroupToken,
  workgroupGroupsStore,
} from "../../../stores/workgroup-groups";
import type { GroupPosition } from "./MenuPosition";

interface GroupMenuProps {
  position: GroupPosition;
  compiledGroups: Accessor<ReturnType<typeof compileWorkgroupGroups>>;
  setGroupMenuError: (value: string) => void;
  proj: { path: string };
  groupsConfig: Accessor<WorkgroupGroupsConfig>;
  groupCreateName: Accessor<string>;
  groupMenuError: Accessor<string>;
  groupCreateWgPath: Accessor<string | null>;
  setGroupCreateWgPath: (value: string | null) => void;
  setGroupCreateName: (value: string) => void;
  setNewLoopTarget: (value: {
    projectPath: string;
    initial: { roomPath: string; workgroup: string; coordinatorName: string };
  }) => void;
}

export function createGroupMenu({
  compiledGroups,
  setGroupMenuError,
  proj,
  groupsConfig,
  groupCreateName,
  groupMenuError,
  groupCreateWgPath,
  setGroupCreateWgPath,
  setGroupCreateName,
  setNewLoopTarget,
  position,
}: GroupMenuProps) {
  const {
    reclampGroupFlyout,
    reclampReplicaCtxMenu,
    resetGroupCreateState,
    groupFlyoutOpen,
    setGroupFlyoutElement,
    groupFlyoutPos,
    cancelGroupFlyoutClose,
    cancelReplicaCtxMenuClose,
    scheduleGroupFlyoutClose,
    scheduleReplicaCtxMenuClose,
    closeReplicaCtxMenu,
    openGroupFlyout,
    activateGroupFlyout,
  } = position;

  const resolveWorkgroupSessionId = (wg: AcWorkgroup): string | null => {
    for (const peer of wg.agents) {
      const s = replicaSession(wg, peer);
      if (s && !s.id.startsWith("inactive-")) return s.id;
    }
    return null;
  };

  const groupAlreadyMatches = (wg: AcWorkgroup, groupId: string) =>
    groupMatchesWorkgroup(compiledGroups(), groupId, wg);
  const toggleExistingGroup = async (wg: AcWorkgroup, groupId: string) => {
    setGroupMenuError("");
    try {
      if (groupAlreadyMatches(wg, groupId)) {
        await workgroupGroupsStore.removeWorkgroupFromGroup(proj.path, groupId, wg.name);
      } else {
        await workgroupGroupsStore.addWorkgroupToGroup(proj.path, groupId, wg.name);
      }
    } catch (error) {
      setGroupMenuError(error instanceof Error ? error.message : String(error));
      reclampGroupFlyout();
      reclampReplicaCtxMenu();
    }
  };

  const nonStopChecked = (wg: AcWorkgroup) => {
    const ns = groupsConfig().nonStop;
    return !!ns && nonStopMatchesWorkgroup(ns, wg);
  };
  const toggleNonStop = async (wg: AcWorkgroup) => {
    setGroupMenuError("");
    try {
      if (nonStopChecked(wg)) {
        await workgroupGroupsStore.removeWorkgroupFromNonStop(proj.path, wg.name);
      } else {
        await workgroupGroupsStore.addWorkgroupToNonStop(proj.path, wg.name);
      }
    } catch (error) {
      setGroupMenuError(error instanceof Error ? error.message : String(error));
      reclampGroupFlyout();
      reclampReplicaCtxMenu();
    }
  };

  const createGroupFromMenu = async (wg: AcWorkgroup) => {
    const name = groupCreateName().trim();
    if (!name) {
      setGroupMenuError("Group name cannot be blank.");
      reclampGroupFlyout();
      reclampReplicaCtxMenu();
      return;
    }
    setGroupMenuError("");
    try {
      await workgroupGroupsStore.createGroupForWorkgroup(proj.path, name, wg.name);
      resetGroupCreateState();
      reclampGroupFlyout();
      reclampReplicaCtxMenu();
    } catch (error) {
      setGroupMenuError(error instanceof Error ? error.message : String(error));
      reclampGroupFlyout();
      reclampReplicaCtxMenu();
    }
  };

  const renderAddToGroupFlyout = (wg: AcWorkgroup) => (
    <Portal>
      <Show when={groupFlyoutOpen()}>
        <div
          class="session-context-flyout"
          role="none"
          ref={setGroupFlyoutElement}
          style={{ left: `${groupFlyoutPos().x}px`, top: `${groupFlyoutPos().y}px` }}
          onMouseEnter={() => {
            cancelGroupFlyoutClose();
            cancelReplicaCtxMenuClose(); // Still inside the menu
          }}
          onMouseLeave={() => {
            scheduleGroupFlyoutClose();
            scheduleReplicaCtxMenuClose(); // Re-armed; the menu cancels it on re-entry
          }}
          onClick={(e) => e.stopPropagation()}
          onContextMenu={(e) => e.stopPropagation()}
          data-ac-testid={`replica.${automationIdPart(wg.path)}.groups.flyout`}
        >
          {/* Built-in Non-stop slot, pinned above the user groups. */}
          <button
            class={
              "session-context-option session-context-group-option " +
              "session-context-group-option-nonstop"
            }
            title={`Watch this room in the ${DEFAULT_NON_STOP_NAME} group`}
            onClick={() => void toggleNonStop(wg)}
            data-ac-testid={`replica.${automationIdPart(wg.path)}.groups.nonstop`}
          >
            <span class="session-context-option-check">{nonStopChecked(wg) ? "✓" : ""}</span>
            <span>{DEFAULT_NON_STOP_NAME}</span>
          </button>
          <For each={groupsConfig().groups}>
            {(group) => {
              const valid = () => !!compileGroupRegex(group);
              const selected = () => groupAlreadyMatches(wg, group.id);
              const removable = () => removeExactGroupToken(group.regex, wg.name) !== null;
              const customMembership = () => selected() && !removable();
              const disabled = () => !valid() || customMembership();
              const title = () => {
                if (!valid()) return "Fix this group's regex before adding a room";
                if (customMembership()) {
                  return "Membership comes from a custom regex. Use Edit groups to change it.";
                }
                return selected() ? "Remove this room from the group" : group.regex;
              };
              return (
                <button
                  class="session-context-option session-context-group-option"
                  classList={{ "context-option-disabled": disabled() }}
                  disabled={disabled()}
                  title={title()}
                  onClick={() => {
                    if (disabled()) return;
                    void toggleExistingGroup(wg, group.id);
                  }}
                  data-ac-testid={
                    `replica.${automationIdPart(wg.path)}.groups.${automationIdPart(group.id)}`
                  }
                >
                  <span class="session-context-option-check">{selected() ? "\u2713" : ""}</span>
                  <span>{group.name}</span>
                </button>
              );
            }}
          </For>
          <Show when={groupsConfig().groups.length === 0}>
            <div class="session-context-note">No groups yet</div>
          </Show>
          <Show when={workgroupGroupsStore.error(proj.path)}>
            {(error) => <div class="session-context-error">{error()}</div>}
          </Show>
          <Show when={groupMenuError()}>
            <div
              class="session-context-error"
              data-ac-testid={`replica.${automationIdPart(wg.path)}.groups.error`}
            >
              {groupMenuError()}
            </div>
          </Show>
          <Show
            when={groupCreateWgPath() === wg.path}
            fallback={
              <button
                class="session-context-option"
                onClick={() => {
                  setGroupCreateWgPath(wg.path);
                  setGroupCreateName("");
                  setGroupMenuError("");
                  reclampGroupFlyout();
                }}
                data-ac-testid={`replica.${automationIdPart(wg.path)}.groups.create`}
              >
                {/* 👥 reads as "a group", which is what this row
                    PRODUCES; it moved here from Add to Group. No colour
                    class: an emoji is painted by the system emoji font and
                    ignores `color`, so one would be dead CSS. */}
                <span class="session-context-option-icon" aria-hidden="true">
                  &#x1F465;
                </span>
                <span>Create new group</span>
              </button>
            }
          >
            <div class="session-context-inline-create">
              {/* Deliberately unconditional: a discovery-driven
                  re-render disposes this subtree (focus falls to <body>
                  regardless), so re-focusing the fresh input preserves
                  typing continuity; the value lives in groupCreateName. */}
              <input
                class="session-context-inline-input"
                ref={(el) => focusOnMount(el)}
                value={groupCreateName()}
                onInput={(e) => setGroupCreateName(e.currentTarget.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    void createGroupFromMenu(wg);
                  }
                }}
                placeholder="Group name"
                data-ac-testid={`replica.${automationIdPart(wg.path)}.groups.create.input`}
              />
              <button
                class="session-context-option"
                onClick={() => void createGroupFromMenu(wg)}
                data-ac-testid={`replica.${automationIdPart(wg.path)}.groups.create.save`}
              >
                Create
              </button>
            </div>
          </Show>
        </div>
      </Show>
    </Portal>
  );

  const renderAddToGroupItem = (wg: AcWorkgroup, replica: AcAgentReplica) => (
    <Show when={replica.isCoordinator}>
      <div class="context-separator" />
      <button
        type="button"
        class="session-context-option"
        data-ac-testid={`replica.${automationIdPart(wg.path)}.newLoop`}
        onClick={() => {
          const projectPath = proj.path;
          const initial = {
            roomPath: wg.path,
            workgroup: wg.name,
            coordinatorName: replica.name,
          };
          closeReplicaCtxMenu();
          setNewLoopTarget({ projectPath, initial });
        }}
      >
        New loop
      </button>
      <button
        class="session-context-option session-context-submenu-trigger"
        onMouseEnter={(e) => openGroupFlyout(e.currentTarget)}
        onMouseLeave={scheduleGroupFlyoutClose}
        onFocus={(e) => openGroupFlyout(e.currentTarget)}
        onClick={(e) => {
          e.preventDefault();
          e.stopPropagation();
          activateGroupFlyout(e.currentTarget);
        }}
        onKeyDown={(e) => {
          if (e.key !== "Enter" && e.key !== " ") return;
          e.preventDefault();
          e.stopPropagation();
          activateGroupFlyout(e.currentTarget);
        }}
        data-ac-testid={`replica.${automationIdPart(wg.path)}.groups.trigger`}
      >
        {/* User-plus, not 👥: this row ADDS a room to a group, it
            does not produce one. Tinted through the class, never a hex. */}
        <span class="session-context-option-icon" aria-hidden="true">
          <UserPlusIcon class="session-context-group-add-icon" />
        </span>
        <span>Add to Group</span>
        <span class="session-context-submenu-arrow">&rsaquo;</span>
      </button>
      {renderAddToGroupFlyout(wg)}
    </Show>
  );

  return {
    resolveWorkgroupSessionId,
    renderAddToGroupItem,
  };
}
