import { Component, Show, createEffect, onCleanup, onMount } from "solid-js";
import type { MainSidebarSide } from "../../shared/types";
import type { ProjectState } from "../stores/project";
import { roomStopsStore } from "../stores/room-stops";
import { startRoomStopsRecorder } from "../stores/room-stops-recorder";
import ProjectPanel from "./ProjectPanel";
import RoomGroupRail from "./RoomGroupRail";
import TemporaryRoomsPanel from "./TemporaryRoomsPanel";

interface SidebarBodyProps {
  railProjects: ProjectState[];
  railSide: MainSidebarSide;
  surface: "embedded" | "sidebar";
  scrollRef: (element: HTMLDivElement) => void;
  /** The first session list is applied; before that, rooms look as if they had no sessions. */
  ready: boolean;
}

const SidebarBody: Component<SidebarBodyProps> = (props) => {
  onMount(() => onCleanup(roomStopsStore.start()));
  createEffect(() => {
    if (props.ready) onCleanup(startRoomStopsRecorder());
  });

  return (
    <div class="sidebar-body" data-rail-side={props.railSide}>
      <Show when={props.railSide === "left"}>
        <RoomGroupRail projects={props.railProjects} surface={props.surface} />
      </Show>
      <div class="sidebar-scrollable" ref={props.scrollRef}>
        <TemporaryRoomsPanel />
        <ProjectPanel />
      </div>
      <Show when={props.railSide === "right"}>
        <RoomGroupRail projects={props.railProjects} surface={props.surface} />
      </Show>
    </div>
  );
};

export default SidebarBody;
