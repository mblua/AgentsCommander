import { createMemo, createSignal, For, Show, type Component } from "solid-js";
import { projectColorStyle, type ProjectColor } from "../../shared/project-color";
import { TEMP_ROOMS_GROUPS_KEY } from "../../shared/temp-rooms";
import { clockStore } from "../../sidebar/stores/clock";
import { normalizeProjectPathForCompare } from "../../sidebar/stores/project-refresh";
import {
  countHiddenExitedRooms,
  DEFAULT_MOBILE_ROOMS_FILTER,
  filterMobileRoomRows,
  formatMobileRoomTime,
  roomAvatarLabel,
  withHideExited,
  type MobileRoomRow,
  type MobileRoomsFilterState,
  type MobileRoomStatus,
} from "./rooms-model";
import "./styles/mobile.css";

export interface MobileRoomsProjectOption {
  key: string;
  name: string;
  color: ProjectColor | null;
}

export interface MobileRoomsViewProps {
  rows: MobileRoomRow[];
  filter: MobileRoomsFilterState;
  onFilterChange: (next: MobileRoomsFilterState) => void;
  projects: MobileRoomsProjectOption[];
  hasTempRooms: boolean;
  ready: boolean;
  onOpenRoom: (row: MobileRoomRow) => void;
}

const STATUS_LABELS: Record<MobileRoomStatus, string> = {
  running: "Running",
  "needs-you": "Needs you",
  waiting: "Waiting",
  exited: "Exited",
};

const ACTIVE_STATUS_OPTIONS: readonly MobileRoomStatus[] = [
  "running",
  "needs-you",
  "waiting",
];

function sameProjectKey(a: string, b: string): boolean {
  if (!a || !b) return a === b;
  return normalizeProjectPathForCompare(a) === normalizeProjectPathForCompare(b);
}

function formatAgentPill(row: MobileRoomRow): string | null {
  if (row.agentLabel && row.profileBadge) {
    return `${row.agentLabel} · ${row.profileBadge}`;
  }
  if (row.agentLabel) return row.agentLabel;
  if (row.profileBadge) return `Profile ${row.profileBadge}`;
  return null;
}

interface SummaryPill {
  label: string;
  style?: { background: string; color: string };
}

const MobileRoomsView: Component<MobileRoomsViewProps> = (props) => {
  const [expanded, setExpanded] = createSignal(false);

  const effectiveStatuses = createMemo<MobileRoomStatus[]>(() =>
    props.filter.hideExited
      ? props.filter.statuses.filter((status) => status !== "exited")
      : props.filter.statuses,
  );

  const visibleRows = createMemo(() => filterMobileRoomRows(props.rows, props.filter));
  const hiddenExitedCount = createMemo(() =>
    countHiddenExitedRooms(props.rows, props.filter),
  );

  const activeFilterPills = createMemo<SummaryPill[]>(() => {
    const pills: SummaryPill[] = [];
    if (props.filter.hideExited) {
      pills.push({ label: "Hide exited" });
    } else {
      pills.push({ label: "Showing exited" });
    }
    for (const status of effectiveStatuses()) {
      pills.push({ label: STATUS_LABELS[status] });
    }
    if (props.filter.projectKey) {
      if (sameProjectKey(props.filter.projectKey, TEMP_ROOMS_GROUPS_KEY)) {
        pills.push({ label: "Temp Rooms" });
      } else {
        const match = props.projects.find((project) =>
          sameProjectKey(project.key, props.filter.projectKey),
        );
        if (match) {
          pills.push({ label: match.name, style: projectColorStyle(match.color) });
        }
      }
    }
    const trimmedQuery = props.filter.query.trim();
    if (trimmedQuery) {
      pills.push({ label: `Search: ${trimmedQuery}` });
    }
    return pills;
  });

  const handleToggleHideExited = (checked: boolean): void => {
    props.onFilterChange(withHideExited(props.filter, checked));
  };

  const handleClearStatuses = (): void => {
    if (props.filter.statuses.length === 0) return;
    props.onFilterChange({ ...props.filter, statuses: [] });
  };

  const handleToggleStatus = (status: MobileRoomStatus): void => {
    const current = effectiveStatuses();
    const next = current.includes(status)
      ? current.filter((item) => item !== status)
      : [...current, status];
    props.onFilterChange({ ...props.filter, statuses: next });
  };

  const handleSelectProject = (projectKey: string): void => {
    const nextKey =
      projectKey !== "" && sameProjectKey(props.filter.projectKey, projectKey)
        ? ""
        : projectKey;
    props.onFilterChange({ ...props.filter, projectKey: nextKey });
  };

  const handleQueryInput = (query: string): void => {
    props.onFilterChange({ ...props.filter, query });
  };

  const handleClearFilters = (): void => {
    const hasLiveRooms = props.rows.some((row) => row.status !== "exited");
    props.onFilterChange({
      ...DEFAULT_MOBILE_ROOMS_FILTER,
      hideExited: hasLiveRooms,
    });
  };

  return (
    <section class="mr-view" aria-label="Rooms" data-ac-testid="mobile.rooms.root">
      <div class="mr-filters" data-ac-testid="mobile.rooms.filters">
        <div class="mr-filters-bar">
          <div class="mr-filter-pills" data-ac-testid="mobile.rooms.activePills">
            <For each={activeFilterPills()}>
              {(pill) => (
                <span class="mr-filter-pill" style={pill.style}>
                  {pill.label}
                </span>
              )}
            </For>
          </div>
          <button
            type="button"
            class="mr-filters-toggle"
            aria-expanded={expanded()}
            data-ac-testid="mobile.rooms.filtersToggle"
            onClick={() => setExpanded((prev) => !prev)}
          >
            {expanded() ? "Collapse" : "Expand"}
          </button>
        </div>

        <Show when={expanded()}>
          <div class="mr-filters-panel" data-ac-testid="mobile.rooms.filtersPanel">
            <label class="mr-toggle-row">
              <input
                type="checkbox"
                checked={props.filter.hideExited}
                data-ac-testid="mobile.rooms.hideExitedToggle"
                onChange={(event) => handleToggleHideExited(event.currentTarget.checked)}
              />
              <span>{`Hide exited orchestrators (${hiddenExitedCount()} hidden)`}</span>
            </label>

            <div class="mr-chips" role="group" aria-label="Filter by status">
              <button
                type="button"
                class="mr-chip"
                aria-pressed={effectiveStatuses().length === 0}
                data-ac-testid="mobile.rooms.statusAll"
                onClick={handleClearStatuses}
              >
                {props.filter.hideExited ? "Active" : "All"}
              </button>
              <For each={ACTIVE_STATUS_OPTIONS}>
                {(status) => (
                  <button
                    type="button"
                    class="mr-chip"
                    aria-pressed={effectiveStatuses().includes(status)}
                    data-ac-testid={`mobile.rooms.status.${status}`}
                    onClick={() => handleToggleStatus(status)}
                  >
                    {STATUS_LABELS[status]}
                  </button>
                )}
              </For>
              <Show when={!props.filter.hideExited}>
                <button
                  type="button"
                  class="mr-chip"
                  aria-pressed={effectiveStatuses().includes("exited")}
                  data-ac-testid="mobile.rooms.status.exited"
                  onClick={() => handleToggleStatus("exited")}
                >
                  {STATUS_LABELS.exited}
                </button>
              </Show>
            </div>

            <div class="mr-chips" role="group" aria-label="Filter by project">
              <button
                type="button"
                class="mr-chip"
                aria-pressed={props.filter.projectKey === ""}
                data-ac-testid="mobile.rooms.projectAll"
                onClick={() => handleSelectProject("")}
              >
                All projects
              </button>
              <For each={props.projects}>
                {(project) => (
                  <button
                    type="button"
                    class="mr-chip"
                    style={projectColorStyle(project.color)}
                    aria-pressed={sameProjectKey(props.filter.projectKey, project.key)}
                    data-ac-testid="mobile.rooms.projectChip"
                    onClick={() => handleSelectProject(project.key)}
                  >
                    {project.name}
                  </button>
                )}
              </For>
              <Show when={props.hasTempRooms}>
                <button
                  type="button"
                  class="mr-chip"
                  aria-pressed={sameProjectKey(props.filter.projectKey, TEMP_ROOMS_GROUPS_KEY)}
                  data-ac-testid="mobile.rooms.tempRoomsChip"
                  onClick={() => handleSelectProject(TEMP_ROOMS_GROUPS_KEY)}
                >
                  Temp Rooms
                </button>
              </Show>
            </div>

            <input
              type="search"
              class="mr-search"
              placeholder="Search rooms..."
              aria-label="Search rooms"
              value={props.filter.query}
              data-ac-testid="mobile.rooms.search"
              onInput={(event) => handleQueryInput(event.currentTarget.value)}
            />
          </div>
        </Show>
      </div>

      <Show
        when={visibleRows().length > 0}
        fallback={
          <div class="mr-list" data-ac-testid="mobile.rooms.list">
            <div class="mr-empty" data-ac-testid="mobile.rooms.empty">
              <Show
                when={props.ready}
                fallback={<span>Loading rooms...</span>}
              >
                <Show
                  when={props.rows.length > 0}
                  fallback={<span>No rooms yet.</span>}
                >
                  <span>No rooms match the active filters.</span>
                  <button
                    type="button"
                    class="mr-clear"
                    data-ac-testid="mobile.rooms.clearFilters"
                    onClick={handleClearFilters}
                  >
                    Clear filters
                  </button>
                </Show>
              </Show>
            </div>
          </div>
        }
      >
        <ul class="mr-list" data-ac-testid="mobile.rooms.list">
          <For each={visibleRows()}>
            {(row) => {
              const agentPill = () => formatAgentPill(row);
              const hasMeta = () =>
                row.activeWorkers.length > 0 ||
                agentPill() !== null ||
                row.telegramBotLabel !== null;
              return (
                <li>
                  <button
                    type="button"
                    class="mr-row"
                    data-ac-testid="mobile.rooms.row"
                    data-room-key={row.key}
                    data-room-status={row.status}
                    onClick={() => props.onOpenRoom(row)}
                  >
                  <div class="mr-avatar" aria-hidden="true">
                    <span>{roomAvatarLabel(row)}</span>
                    <span
                      class="mr-dot"
                      classList={{
                        "mr-dot-running": row.status === "running",
                        "mr-dot-pending": row.status === "needs-you",
                        "mr-dot-waiting": row.status === "waiting",
                        "mr-dot-exited": row.status === "exited",
                      }}
                    />
                  </div>

                  <div class="mr-body">
                    <div class="mr-top">
                      <span class="mr-title">{row.title}</span>
                      <span class="mr-time" data-ac-testid="mobile.rooms.rowTime">
                        {formatMobileRoomTime(row.activityAtMs, clockStore.nowMs)}
                      </span>
                    </div>

                    <div class="mr-identity">
                      <Show when={row.projectName !== null}>
                        <span
                          class="mr-chip-project"
                          style={projectColorStyle(row.projectColor)}
                        >
                          {row.projectName}
                        </span>
                      </Show>
                      <Show when={!row.isRootAgent}>
                        <span class="mr-chip-room">{row.roomTag}</span>
                      </Show>
                      <span
                        class="mr-chip-ctx"
                        classList={{
                          "mr-chip-ctx-high":
                            row.contextPercent !== null && row.contextPercent >= 75,
                        }}
                      >
                        {row.contextPercent !== null ? `CTX ${row.contextPercent}%` : "CTX --%"}
                      </span>
                    </div>

                    <div class="mr-sub">
                      <span class="mr-preview">{row.preview}</span>
                      <Show when={row.pendingQuestions > 0}>
                        <span
                          class="mr-pending-badge"
                          aria-label={`${row.pendingQuestions} pending questions`}
                        >
                          {row.pendingQuestions}
                        </span>
                      </Show>
                    </div>

                    <Show when={hasMeta()}>
                      <div class="mr-meta">
                        <Show when={row.activeWorkers.length > 0}>
                          <span class="mr-pill mr-pill-workers">
                            {`Workers: ${row.activeWorkers.join(", ")}`}
                          </span>
                        </Show>
                        <Show when={agentPill()}>
                          {(text) => (
                            <span class="mr-pill mr-pill-agent">{text()}</span>
                          )}
                        </Show>
                        <Show when={row.telegramBotLabel}>
                          {(bot) => (
                            <span class="mr-pill mr-pill-telegram">{`Telegram: ${bot()}`}</span>
                          )}
                        </Show>
                      </div>
                    </Show>
                  </div>
                  </button>
                </li>
              );
            }}
          </For>
        </ul>
      </Show>
    </section>
  );
};

export default MobileRoomsView;
