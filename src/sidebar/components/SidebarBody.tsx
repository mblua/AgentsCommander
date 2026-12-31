import { Component, Show, createEffect, onCleanup, onMount } from "solid-js";
import { sidebarCompact } from "../../shared/sidebar-compact";
import { onShowRoomRequested } from "../../shared/show-room";
import { settingsStore } from "../../shared/stores/settings";
import type { MainSidebarSide } from "../../shared/types";
import { createRailReveal } from "../rail-reveal";
import { revealRoom } from "../room-reveal";
import type { ProjectState } from "../stores/project";
import { railHeldBy } from "../stores/rail-hold";
import { roomStopsStore } from "../stores/room-stops";
import { startRoomStopsRecorder } from "../stores/room-stops-recorder";
import { sidebarViewStore, type SidebarView } from "../stores/sidebar-view";
import ProjectPanel from "./ProjectPanel";
import RoomGroupRail from "./RoomGroupRail";
import TemporaryRoomsPanel from "./TemporaryRoomsPanel";
import UpdatesView from "./UpdatesView";

interface SidebarBodyProps {
  railProjects: ProjectState[];
  railSide: MainSidebarSide;
  surface: "embedded" | "sidebar";
  scrollRef: (element: HTMLDivElement) => void;
  /** The first session list is applied; before that, rooms look as if they had no sessions. */
  ready: boolean;
}

const MENUS = ".session-context-menu, .session-context-flyout";

/** Every menu of the sidebar closes on a `click` in `window`, but the right click that
 * opens another one never gets there. */
function closeOpenMenus({ target }: MouseEvent): void {
  if (!document.querySelector(MENUS)) return;
  if (target instanceof Element && target.closest(MENUS)) return;
  window.dispatchEvent(new Event("click"));
}

/** `Rooms` and `Updates`. The order button is not a tab, so it stays out of the `tablist`. */
const ViewTabs: Component = () => {
  const tabs: Partial<Record<SidebarView, HTMLButtonElement>> = {};
  const chosen = (view: SidebarView) => sidebarViewStore.view() === view;
  const newest = sidebarViewStore.newestFirst;

  const navigate = (event: KeyboardEvent): void => {
    const other: SidebarView = chosen("rooms") ? "updates" : "rooms";
    const keys: Record<string, SidebarView> = {
      ArrowLeft: other, ArrowRight: other, Home: "rooms", End: "updates",
    };
    const next = keys[event.key];
    if (!next) return;
    event.preventDefault();
    sidebarViewStore.show(next);
    tabs[next]?.focus();
  };

  return (
    <div class="sidebar-view-bar">
      <div class="sidebar-view-tabs" role="tablist" aria-label="Rooms view">
        <button
          type="button"
          role="tab"
          id="sidebar-rooms-tab"
          class="sidebar-view-tab"
          ref={(button) => { tabs.rooms = button; }}
          aria-selected={chosen("rooms")}
          aria-controls="sidebar-rooms-panel"
          tabIndex={chosen("rooms") ? 0 : -1}
          title="Rooms"
          data-ac-testid="sidebar.view.rooms"
          data-ac-role="tab"
          onClick={() => sidebarViewStore.show("rooms")}
          onKeyDown={navigate}
        >
          Rooms
        </button>
        <button
          type="button"
          role="tab"
          id="sidebar-updates-tab"
          class="sidebar-view-tab sidebar-updates-tab"
          ref={(button) => { tabs.updates = button; }}
          aria-selected={chosen("updates")}
          aria-controls="sidebar-updates-panel"
          tabIndex={chosen("updates") ? 0 : -1}
          title="Rooms that stopped working and you have not dismissed"
          data-ac-testid="sidebar.view.updates"
          data-ac-role="tab"
          onClick={() => sidebarViewStore.show("updates")}
          onKeyDown={navigate}
        >
          Updates
          <Show when={roomStopsStore.status() === "ready"}>
            <span class="updates-count" classList={{ zero: roomStopsStore.visible().length === 0 }}>
              {roomStopsStore.visible().length}
            </span>
          </Show>
        </button>
      </div>
      <Show when={chosen("updates")}>
        <button
          type="button"
          class="updates-order"
          title={newest() ? "Show oldest first" : "Show newest first"}
          aria-label={newest()
            ? "Newest first. Show oldest first"
            : "Oldest first. Show newest first"}
          data-ac-testid="updates.order"
          onClick={() => sidebarViewStore.toggleOrder()}
        >
          {newest() ? "Newest" : "Oldest"} ⇅
        </button>
      </Show>
    </div>
  );
};

const SidebarBody: Component<SidebarBodyProps> = (props) => {
  onMount(() => onCleanup(roomStopsStore.start()));
  onMount(() => {
    window.addEventListener("contextmenu", closeOpenMenus, true);
    onCleanup(() => window.removeEventListener("contextmenu", closeOpenMenus, true));
  });
  onMount(() => onCleanup(onShowRoomRequested(revealRoom)));
  createEffect(() => {
    if (props.ready) onCleanup(startRoomStopsRecorder());
  });

  let body!: HTMLDivElement;
  let strip!: HTMLButtonElement;
  // Compact mode leaves only the rail, so there it never hides.
  const autoHide = () =>
    (settingsStore.current?.autoHideGroupRail ?? true) && !sidebarCompact();
  const reveal = createRailReveal({
    side: () => props.railSide,
    active: autoHide,
    held: () => railHeldBy(),
    parts: () => ({
      body, strip, rail: body.querySelector<HTMLElement>(".workgroup-group-rail")!,
    }),
  });
  /** The strip goes first on both sides, so Tab moves from it into the rail. */
  const Rail: Component = () => (
    <>
      <Show when={autoHide()}>
        <button
          type="button"
          class="rail-strip"
          ref={strip}
          aria-label="Show groups"
          aria-expanded={reveal.out()}
          data-ac-testid="sidebar.rail.strip"
          onClick={reveal.onStripClick}
        />
      </Show>
      <RoomGroupRail projects={props.railProjects} surface={props.surface} />
    </>
  );

  return (
    <div
      class="sidebar-body"
      classList={{
        "rail-auto": autoHide(),
        "rail-out": autoHide() && reveal.out(),
        "rail-dialog": autoHide() && railHeldBy("dialog"),
      }}
      data-rail-side={props.railSide}
      ref={body}
    >
      <Show when={props.railSide === "left"}>
        <Rail />
      </Show>
      <div class="sidebar-segment">
        <ViewTabs />
        {/* Hidden, never unmounted: its panels listen for branches, CI and closings. */}
        <div
          class="sidebar-scrollable"
          role="tabpanel"
          id="sidebar-rooms-panel"
          aria-labelledby="sidebar-rooms-tab"
          hidden={sidebarViewStore.view() !== "rooms"}
          ref={props.scrollRef}
        >
          <TemporaryRoomsPanel />
          <ProjectPanel />
        </div>
        <UpdatesView ready={props.ready} />
      </div>
      <Show when={props.railSide === "right"}>
        <Rail />
      </Show>
    </div>
  );
};

export default SidebarBody;
