// Question board filter bar: desktop full bar or embedded collapsible summary bar.
import { For, Show, createEffect, createSignal, type Component } from "solid-js";
import { ZOOM_MAX, ZOOM_MIN, ZOOM_STEP } from "../shared/zoom";
import type { BoardFilters, StateFilter } from "./board";

export interface FilterBarProps {
  barRef?: (el: HTMLDivElement) => void;
  filters: BoardFilters;
  projects: readonly string[];
  rooms: readonly string[];
  focus: boolean;
  collapsible?: boolean;
  zoom?: number;
  zoomReady?: boolean;
  onFilterChange: (patch: Partial<BoardFilters>) => void;
  onFocusChange: (enabled: boolean) => void;
  onClearFilters: () => void;
  onZoomChange?: (value: number) => void;
}

const STATE_LABELS: Record<StateFilter, string> = {
  open: "Open",
  closed: "Closed",
  all: "All",
};

const FilterBar: Component<FilterBarProps> = (props) => {
  const [expanded, setExpanded] = createSignal(false);
  let projectSelect: HTMLSelectElement | undefined;
  let roomSelect: HTMLSelectElement | undefined;

  // Run after Solid inserts options; skip while collapsed and re-sync immediately on expand.
  createEffect(() => {
    if (props.collapsible && !expanded()) {
      projectSelect = undefined;
      roomSelect = undefined;
      return;
    }
    const { project, room } = props.filters;
    const projectOptions = props.projects;
    const roomOptions = props.rooms;
    if (projectSelect) {
      projectSelect.value = projectOptions.includes(project) ? project : "";
    }
    if (roomSelect) {
      roomSelect.value = roomOptions.includes(room) ? room : "";
    }
  });

  const renderStateSelect = () => (
    <select
      aria-label="State"
      data-ac-testid="questions.filter.state"
      value={props.filters.state}
      onChange={(e) => props.onFilterChange({ state: e.currentTarget.value as StateFilter })}
    >
      <option value="open">Open</option>
      <option value="closed">Closed</option>
      <option value="all">All</option>
    </select>
  );

  return (
    <div class="qb-bar" ref={(el) => props.barRef?.(el)}>
      <Show
        when={!props.collapsible || expanded()}
        fallback={(
          <div class="qb-bar-collapsed">
            <div class="qb-bar-summary" aria-label="Filters">
              <span class="qb-filter-pill">State: {STATE_LABELS[props.filters.state]}</span>
              <Show when={props.filters.project}>
                {(project) => <span class="qb-filter-pill">Project: {project()}</span>}
              </Show>
              <Show when={props.filters.room}>
                {(room) => <span class="qb-filter-pill">Room: {room()}</span>}
              </Show>
              <Show when={props.filters.text.trim()}>
                {(text) => <span class="qb-filter-pill">Search: {text()}</span>}
              </Show>
              <Show when={props.focus && !props.filters.room}>
                <span class="qb-filter-pill">Focus</span>
              </Show>
            </div>
            <button
              type="button"
              class="qb-bar-toggle"
              data-ac-testid="questions.filtersToggle"
              aria-expanded={false}
              onClick={() => setExpanded(true)}
            >
              Expand
            </button>
          </div>
        )}
      >
        <input
          type="search"
          data-ac-testid="questions.search"
          placeholder="Search text..."
          aria-label="Search text"
          value={props.filters.text}
          onInput={(e) => props.onFilterChange({ text: e.currentTarget.value })}
        />
        <Show when={props.collapsible}>{renderStateSelect()}</Show>
        <select
          aria-label="Project"
          data-ac-testid="questions.filter.project"
          ref={(el) => { projectSelect = el; }}
          onChange={(e) => props.onFilterChange({ project: e.currentTarget.value })}
        >
          <option value="">All projects</option>
          <For each={props.projects}>{(p) => <option value={p}>{p}</option>}</For>
        </select>
        <select
          aria-label="Room"
          data-ac-testid="questions.filter.room"
          ref={(el) => { roomSelect = el; }}
          onChange={(e) => props.onFilterChange({ room: e.currentTarget.value })}
        >
          <option value="">All rooms</option>
          <For each={props.rooms}>{(r) => <option value={r}>{r}</option>}</For>
        </select>
        <Show when={!props.collapsible}>{renderStateSelect()}</Show>
        <label class="qb-group" style={{ display: props.filters.room ? "none" : undefined }}>
          <input
            type="checkbox"
            data-ac-testid="questions.focus"
            checked={props.focus}
            onChange={(e) => props.onFocusChange(e.currentTarget.checked)}
          />
          <span>Focus: one room at a time</span>
        </label>
        <Show when={props.collapsible}>
          <button
            type="button"
            class="qb-clear-filters"
            data-ac-testid="questions.clearFilters"
            onClick={() => props.onClearFilters()}
          >
            Clear filters
          </button>
          <button
            type="button"
            class="qb-bar-toggle"
            data-ac-testid="questions.filtersToggle"
            aria-expanded={true}
            onClick={() => setExpanded(false)}
          >
            Collapse
          </button>
        </Show>
        <Show when={!props.collapsible}>
          <div class="qb-zoom">
            <button
              type="button"
              aria-label="Zoom out"
              disabled={!props.zoomReady || (props.zoom ?? 1) <= ZOOM_MIN}
              onClick={() => props.onZoomChange?.((props.zoom ?? 1) - ZOOM_STEP)}
            >−</button>
            <button
              type="button"
              title="Reset zoom to 100%"
              aria-label={`Zoom ${Math.round((props.zoom ?? 1) * 100)}%, reset to 100%`}
              disabled={!props.zoomReady}
              onClick={() => props.onZoomChange?.(1)}
            >{Math.round((props.zoom ?? 1) * 100)}%</button>
            <button
              type="button"
              aria-label="Zoom in"
              disabled={!props.zoomReady || (props.zoom ?? 1) >= ZOOM_MAX}
              onClick={() => props.onZoomChange?.((props.zoom ?? 1) + ZOOM_STEP)}
            >+</button>
          </div>
        </Show>
      </Show>
    </div>
  );
};

export default FilterBar;
