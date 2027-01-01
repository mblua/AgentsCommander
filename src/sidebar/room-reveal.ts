// Brings the room of a session into view in the `Rooms` tab, without selecting it.
import { setSidebarCompactMode } from "../shared/sidebar-compact";
import { toastStore } from "../shared/stores/toasts";
import { ROW_KEY_PROXY_CLASS } from "./components/RowKeyProxy";
import { projectCollapseStore, projectPanelCollapseKey } from "./stores/project-collapse";
import { normalizeProjectPathForCompare } from "./stores/project-refresh";
import { loadedRooms, type LoadedRoom } from "./stores/room-stops";
import { sessionsStore } from "./stores/sessions";
import { sidebarFilter } from "./stores/sidebar-filter";
import { sidebarViewStore } from "./stores/sidebar-view";
import { workgroupGroupsStore, type WorkgroupGroupSelection } from "./stores/workgroup-groups";

const NOT_LOADED =
  "This session's room is not in the sidebar. Its project may be archived or not loaded.";
const NO_GROUP = "This room is in no visible group. Show the All group of its project.";
const SECTIONS = ["coordinators", "selected-workgroup", "workgroups"] as const;

interface PanelSections {
  isPanelCollapsed: (key: string) => boolean;
  togglePanelCollapsed: (key: string) => void;
}

let panel: PanelSections | null = null;

/** Returns the function that removes these sections. */
export function registerPanelSections(sections: PanelSections): () => void {
  panel = sections;
  return () => {
    if (panel === sections) panel = null;
  };
}

function roomOf(workingDirectory: string): LoadedRoom | undefined {
  const folder = normalizeProjectPathForCompare(workingDirectory);
  for (const [path, loaded] of loadedRooms()) {
    if (folder === path || folder.startsWith(`${path}/`)) return loaded;
  }
  return undefined;
}

/** The keyboard button of the first row that stands for the room, from top to bottom. */
function drawnRow({ room }: LoadedRoom): HTMLElement | undefined {
  const orchestrators = room.agents.filter((agent) => agent.isCoordinator);
  const paths = new Set([room, ...orchestrators].map(({ path }) => path));
  const rows = document.querySelectorAll<HTMLElement>(
    `#sidebar-rooms-panel .${ROW_KEY_PROXY_CLASS}`,
  );
  return [...rows].find((row) => {
    if (!paths.has(row.parentElement?.title ?? "")) return false;
    // Some sidebar styles do not show the Orchestrators section.
    const section = row.closest(".coord-quick-access-group");
    return !section || getComputedStyle(section).display !== "none";
  });
}

/** Opens one collapsed section at a time; one that does not show the room is closed again. */
function openSection(loaded: LoadedRoom): boolean {
  if (drawnRow(loaded)) return true;
  for (const section of SECTIONS) {
    const key = projectPanelCollapseKey(loaded.projectPath, section);
    if (!panel?.isPanelCollapsed(key)) continue;
    panel.togglePanelCollapsed(key);
    if (drawnRow(loaded)) return true;
    panel.togglePanelCollapsed(key);
  }
  return false;
}

function openRow(loaded: LoadedRoom): boolean {
  if (openSection(loaded)) return true;
  if (sessionsStore.showCategories) return false;
  sessionsStore.toggleShowCategories();
  if (openSection(loaded)) return true;
  sessionsStore.toggleShowCategories();
  return false;
}

/** `All` can be hidden in a project: then the first group that shows the room is chosen. */
function leaveFilters(loaded: LoadedRoom): boolean {
  const { projectPath } = loaded;
  sidebarFilter.setPattern("");
  const choices: WorkgroupGroupSelection[] = [
    { kind: "all" },
    ...workgroupGroupsStore.config(projectPath).groups.map(
      ({ id }) => ({ kind: "group", id }) as const,
    ),
    { kind: "nonstop" },
    workgroupGroupsStore.selection(projectPath),
  ];
  return choices.some((selection) => {
    workgroupGroupsStore.select(projectPath, selection);
    return openRow(loaded);
  });
}

/** Runs in a later frame: choosing a group scrolls the list first, in a microtask. */
function pointAt(loaded: LoadedRoom): void {
  requestAnimationFrame(() => {
    const row = drawnRow(loaded);
    if (!row) return;
    // Rows change height while the sidebar leaves compact mode.
    if (row.closest(".ac-sidebar-animating")) {
      pointAt(loaded);
      return;
    }
    row.scrollIntoView({ block: "center" });
    row.focus({ preventScroll: true });
    row.classList.remove("room-revealed");
    void row.offsetWidth; // restarts the blink
    row.classList.add("room-revealed");
    row.addEventListener("animationend", () => row.classList.remove("room-revealed"), {
      once: true,
    });
  });
}

export function revealRoom(workingDirectory: string): void {
  const loaded = roomOf(workingDirectory);
  if (!loaded) {
    toastStore.error(NOT_LOADED);
    return;
  }
  setSidebarCompactMode(false);
  sidebarViewStore.show("rooms");
  projectCollapseStore.setProjectCollapsed(loaded.projectPath, false);
  if (openRow(loaded) || leaveFilters(loaded)) pointAt(loaded);
  else toastStore.error(NO_GROUP);
}
