# Frontend state owners

Each store module under `src/*/stores/` owns the data listed here. A component reads owned data
from its store. A local copy is allowed only for a draft, an optimistic override or a
read-modify-write before a save, with a comment saying which.

`src/shared/state-owners-map.test.ts` fails when a store module is missing from this map or a
mapped path no longer exists. Add one line here when you add a store module.

| Store module | Owner export | Data owned |
| --- | --- | --- |
| `src/shared/stores/settings.ts` | `settingsStore` | whole `AppSettings` (reloads on coding-agent and room-idle settings events, on reconnect and on explicit `refresh()`) |
| `src/shared/stores/toasts.ts` | `toastStore` | toast list and timers |
| `src/shared/stores/resourceMonitor.ts` | `resourceMonitorStore` | resource snapshot, loading, error, last update, stale |
| `src/sidebar/stores/sessions.ts` | `sessionsStore` | sessions, active id, selection, teams, team filter, show-inactive and categories, repos, activity and context % per session, comanaged flags, sidebar pointer and menu state |
| `src/sidebar/stores/sessions-helpers.ts` | (none) | pure helpers for `sessionsStore`, no state |
| `src/sidebar/stores/project.ts` | `projectStore` | loaded projects, archived paths, loading, last load error |
| `src/sidebar/stores/project-merge.ts` | (none) | pure merge helpers for `projectStore`, no state |
| `src/sidebar/stores/unleashed-replicas.ts` | `unleashedReplicasStore` | per-replica Unleash overrides keyed by normalized path (#4752) |
| `src/sidebar/stores/temp-rooms.ts` | `tempRoomsStore` | temp-room list and its rail projection (#4805) |
| `src/sidebar/stores/project-refresh.ts` | (none) | pure path-compare helpers for `projectStore`, no state |
| `src/sidebar/stores/project-collapse.ts` | `projectCollapseStore` | ProjectPanel section collapse map |
| `src/sidebar/stores/rail-collapse.ts` | `railCollapseStore` | rail project collapse map, favorites collapsed |
| `src/sidebar/stores/rail-hold.ts` | module functions | what keeps the auto-hiding rail out (drag, menu, dialog), by owner, not persisted |
| `src/sidebar/stores/workgroup-groups.ts` | `workgroupGroupsStore` | workgroup group config per project, active project key |
| `src/sidebar/stores/coding-agents.ts` | `codingAgentsStore` | coding-agent catalog, reseedable commands, load state and error |
| `src/sidebar/stores/agent-update-overview.ts` | `agentUpdateOverviewStore` | agent update rows, install states |
| `src/sidebar/stores/replica-volatile.ts` | `replicaVolatileStore` | per-replica volatile git, branch, dirty and last-message data |
| `src/sidebar/stores/remote-activity.ts` | `remoteActivityStore` | remote activity by path |
| `src/sidebar/stores/room-activity.ts` | module functions | room activity entries (observer-counted) |
| `src/sidebar/stores/room-stops.ts` | `roomStopsStore` | room-stops list as the backend last sent it, first-load failure |
| `src/sidebar/stores/room-stops-recorder.ts` | module functions | pending stop confirmations and their retries |
| `src/sidebar/stores/team-idle-watcher.ts` | module functions | OS focus, busy-to-idle grace state |
| `src/sidebar/stores/ci-activity-stamp.ts` | module functions | previous CI activity per key |
| `src/sidebar/stores/coordinator-close.ts` | `pendingCoordinatorClose` | pending coordinator-close request |
| `src/sidebar/stores/auto-unarchive.ts` | `autoUnarchiveStore` | auto-unarchive notices |
| `src/sidebar/stores/bridges.ts` | `bridgesStore` | Telegram bridges list |
| `src/sidebar/stores/clock.ts` | `clockStore` | shared `nowMs` tick |
| `src/sidebar/stores/sidebar-filter.ts` | `sidebarFilter` | sidebar regex filter open flag and pattern, not persisted (#4785) |
| `src/sidebar/stores/sidebar-view.ts` | `sidebarViewStore` | chosen sidebar tab and order of `Updates`, not persisted |
| `src/sidebar/stores/project-archive-test-helpers.ts` | (none) | test fixture, no app state |
| `src/main/stores/centralView.ts` | `centralViewStore` | central view (terminal and others) |
| `src/main/stores/error-modal.ts` | `errorModalStore` | error log entries, index |
| `src/main/stores/home.ts` | `homeStore` | home panel visible, content, loading, error |
| `src/main/stores/tutorial.ts` | `tutorialStore` | running tutorial context (active, step state; not saved) |
| `src/main/stores/tutorial-progress.ts` | `tutorialProgressStore` | saved tutorial flags: loaded, hint dismissed, team tutorial completed |
| `src/main/stores/root-message-tutorial.ts` | `rootMessageStore` | running root-message tutorial flag (active; not saved) |
| `src/main/stores/webBrowser.ts` | `webBrowserStore` | web browser snapshot, error |
| `src/main/stores/question-board-view.ts` | `questionBoardViewStore` | project and room the question board page last reported from the web browser |
| `src/terminal/stores/terminal.ts` | `terminalStore` | active task snapshot, read state, task cache |
| `src/spec-board/stores/spec-board.ts` | `specBoardStore` | spec-board state |
