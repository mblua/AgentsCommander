import { entityDirNumber, entityShortLabel } from "../../shared/entity-prefix";
import type {
  AcAgentReplica, AcWorkgroup, NonStopGroupConfig, WorkgroupGroup,
} from "../../shared/types";
import type { ProjectState } from "../stores/project";
import {
  groupMatchesWorkgroup, nonStopDisplayName, nonStopMatchesWorkgroup,
  type CompiledWorkgroupGroup, type WorkgroupGroupSelection,
} from "../stores/workgroup-groups";
import {
  isReplicaWorking, splitRoomsByActive, roomCiRunning, roomHasBlockedMenu, roomHasRaisedHand,
} from "./room-session";

export interface GroupButton {
  key: string;
  name: string;
  counter: string;
  working: boolean;
  raiseHand: boolean;
  blockedMenu: boolean;
  selection: WorkgroupGroupSelection;
  rooms: AcWorkgroup[];
  title: string;
  reorderable: boolean;
  groupId: string | null;
  groupIndex: number | null;
}

export type RailContextTarget =
  | { kind: "project"; projectPath: string }
  | { kind: "group"; projectPath: string; groupId: string }
  | { kind: "nonstop"; projectPath: string };

function roomNumber(name: string): number {
  return entityDirNumber(name) ?? Number.MAX_SAFE_INTEGER;
}

function roomTooltipLabel(roomName: string): string {
  return entityShortLabel(roomName) ?? roomName;
}

export function tooltipFor(folderName: string, rooms: AcWorkgroup[]): string {
  // ONE list and ONE sort over both row kinds: a working replica entry
  // (`replica` set) and a room's CI entry (`replica` null). Room number is the
  // primary key for both, so a CI-only wg1 sorts above a working wg2; an
  // "append CI after the replicas" rule would invert that.
  const entries: { room: AcWorkgroup; replica: AcAgentReplica | null }[] = [];
  for (const room of rooms) {
    for (const replica of room.agents) {
      if (isReplicaWorking(room, replica)) entries.push({ room, replica });
    }
    if (roomCiRunning(room)) entries.push({ room, replica: null });
  }
  const rows = [...entries]
    .sort((a, b) => {
      const roomDelta = roomNumber(a.room.name) - roomNumber(b.room.name);
      if (roomDelta !== 0) return roomDelta;
      if (!a.replica || !b.replica) return (a.replica ? 0 : 1) - (b.replica ? 0 : 1);
      return a.replica.name.localeCompare(b.replica.name, "en", {
        sensitivity: "base", numeric: true
      });
    })
    .map(({ room, replica }) =>
      `${roomTooltipLabel(room.name)}:(${replica ? replica.name : "CI"})`
    );
  const body = rows.length > 0 ? rows.join("\n") : "No running agents";
  return `${folderName}\n${body}`;
}

export function buttonContent(
  projectPath: string,
  name: string,
  rooms: AcWorkgroup[]
): Pick<GroupButton, "name" | "counter" | "working" | "raiseHand" | "blockedMenu"> {
  // The counter and the dot read the active meaning (session working OR
  // room CI running). The `working` field name is kept: renaming it would touch
  // RailButton and the dot testids for no behavior gain.
  const active = splitRoomsByActive(projectPath, rooms).active.length;
  return {
    name,
    counter: `${active}/${rooms.length}`,
    working: active > 0,
    raiseHand: rooms.some(roomHasRaisedHand),
    blockedMenu: rooms.some(roomHasBlockedMenu),
  };
}

export type RailButtonTestIds = {
  button: string;
  raiseHand: string;
  blockedMenu: string;
  dot: string;
};

export function projectRailTestIds(key: string): RailButtonTestIds {
  return {
    button: `workgroupGroups.button.${key}`,
    raiseHand: `workgroupGroups.raiseHand.${key}`,
    blockedMenu: `workgroupGroups.blockedMenu.${key}`,
    dot: `workgroupGroups.dot.${key}`,
  };
}

export function favoriteRailTestIds(folderName: string, groupId: string): RailButtonTestIds {
  const key = `${folderName}.${groupId}`;
  return {
    button: `workgroupGroups.favoriteButton.${key}`,
    raiseHand: `workgroupGroups.favoriteRaiseHand.${key}`,
    blockedMenu: `workgroupGroups.favoriteBlockedMenu.${key}`,
    dot: `workgroupGroups.favoriteDot.${key}`,
  };
}

// A DISJOINT prefix on purpose, not `favoriteRailTestIds(folderName, "nonstop")`.
// That helper keys on the group id, and nothing reserves the string "nonstop":
// `createGroupId` falls back to `group-N` (:373-382) and settings.50.personal.no-git.json is
// hand-editable. A real group with id "nonstop" would then emit a duplicate
// data-ac-testid, which the automation bridge rejects as `duplicate_selector`.
export function nonStopFavoriteRailTestIds(folderName: string): RailButtonTestIds {
  return {
    button: `workgroupGroups.favoriteNonStopButton.${folderName}`,
    raiseHand: `workgroupGroups.favoriteNonStopRaiseHand.${folderName}`,
    blockedMenu: `workgroupGroups.favoriteNonStopBlockedMenu.${folderName}`,
    dot: `workgroupGroups.favoriteNonStopDot.${folderName}`,
  };
}

export function groupButtonFor(
  project: ProjectState,
  group: WorkgroupGroup,
  groupIndex: number | null,
  reorderable: boolean,
  compiled: readonly CompiledWorkgroupGroup[]
): GroupButton {
  const rooms = project.workgroups.filter((room) =>
    groupMatchesWorkgroup(compiled, group.id, room)
  );
  return {
    key: group.id,
    ...buttonContent(project.path, group.name, rooms),
    selection: { kind: "group", id: group.id },
    rooms,
    title: tooltipFor(project.folderName, rooms),
    reorderable,
    groupId: group.id,
    groupIndex,
  };
}

// Built here, not inline in ProjectRailSection, because the Favorites
// section renders the SAME entry. Two copies would drift on display name,
// counter, running dot, raise-hand or tooltip.
export function nonStopButtonFor(project: ProjectState, nonStop: NonStopGroupConfig): GroupButton {
  const rooms = project.workgroups.filter((room) => nonStopMatchesWorkgroup(nonStop, room));
  return {
    key: "nonstop",
    ...buttonContent(project.path, nonStopDisplayName(nonStop.name), rooms),
    selection: { kind: "nonstop" },
    rooms,
    title: tooltipFor(project.folderName, rooms),
    reorderable: false,
    groupId: null,
    groupIndex: null,
  };
}

// Keyed on the selection, not on `groupId`. The Non-stop button carries
// `groupId: null` because it is not a `groups[]` record, so the previous
// `button.groupId ? group : project` ternary routed it to the project target and
// the Favorite item never rendered.
export function railContextTargetFor(projectPath: string, button: GroupButton): RailContextTarget {
  if (button.selection.kind === "nonstop") return { kind: "nonstop", projectPath };
  if (button.groupId) return { kind: "group", projectPath, groupId: button.groupId };
  return { kind: "project", projectPath };
}

export function buttonIdentity(button: GroupButton): string {
  return JSON.stringify([
    button.selection.kind,
    button.selection.kind === "group" ? button.selection.id : null
  ]);
}
