# Directory layout

For anyone who needs to know where AgentsCommander keeps its on-disk data, which files are shared with the team, and which are per-instance state you must never share.

A new entity directory is always `room-<N>-<team>`, where `<N>` is the room number zero-padded to the width of the `roomNumberMask` setting (default `##`, two digits, so `room-01-<team>`); a number wider than the mask is never truncated. Every `wg-*` directory that already exists keeps its name and stays fully supported; nothing on disk is renamed or converted. The CLI names `room`, `purge-room` and `--room` are canonical, and `workgroup`, `purge-wg`, `--wg` and `--workgroup` remain accepted as deprecated aliases that a later release will remove.

AgentsCommander keeps its on-disk data in two distinct trees:

| Tree | Location | Scope |
|---|---|---|
| Project `.ac/` | `<project>/.ac/` | Shared team and tool configuration. Version it in its own [Agents config repo](../glossary.md#agents-config-repo) (recommended), track it inside a work repo, or leave it untracked |
| Application config dir | Selected by the config-dir rule below | Machine-local application state, never shared |

In the deployment documented below, the adjacent candidate is selected: the binary is `agentscommander_ac2.exe` beside the project root, so the two trees are `D:\0_repos\AgentsCommander_iac\.ac` and `D:\0_repos\AgentsCommander_iac\.agentscommander_ac2`. This example describes that deployment, not every package layout.

## The config-dir selection rule

AC resolves the application config directory once per process (`src-tauri/src/config/mod.rs`, `resolve_instance_location`):

- A nonblank `AGENTSCOMMANDER_CONFIG_DIR` override wins; AC uses its value verbatim. An override skips adjacent-directory selection and its write probe.
- Without an override, an executable without an underscore suffix, such as `agentscommander.exe`, uses `$HOME/.agentscommander` and never checks an adjacent directory.
- An executable with an underscore suffix, `agentscommander_<suffix>.exe`, probes the writability of its adjacent `.agentscommander_<suffix>` directory and uses only that directory, never `$HOME`. A conclusively unwritable directory stops startup, and the message tells you to move the executable to a writable folder or set `AGENTSCOMMANDER_CONFIG_DIR`. An indeterminate write result also stops startup, and that message tells you to set `AGENTSCOMMANDER_CONFIG_DIR`.

AC does not automatically discover, move, copy or merge configuration from older folders; it reads a folder only when this rule selects it. See [Settings left by published releases](../features/portable-instances.md#settings-left-by-published-releases) for historical and recovery context.

Debug builds also accept the internal `AGENTSCOMMANDER_TEST_CONFIG_DIR` when no nonblank public override is set; release builds ignore it. See [Portable instances](../features/portable-instances.md#config-directory-rule) for the full operational rule, including AppImage behavior.

These examples assume no config-directory override and a successful write probe for the suffixed executable:

```text
C:\tools\agentscommander.exe        ->  $HOME/.agentscommander/
C:\tools\agentscommander_ac2.exe    ->  C:\tools\.agentscommander_ac2\
```

- The adjacent candidate's stem comes from the running executable only. Renaming changes that candidate; the override takes precedence over it. Only suffixed executables without an effective override reach the adjacent write probe.
- Replica agent directories inside rooms always follow the executable-stem naming, `.<stem>` (example: `__agent_dev-rust/.agentscommander_ac2/`); that local name is independent of the application's selected config location.

The rule has two consequences:

- `.ac/` is shared: version it so the team gets the same agents, teams, and tool configuration; see the layouts in the table above.
- The selected application config dir is machine-local: never commit or share it. It holds tokens, sessions, logs, and other local state. AC writes a `.gitignore` inside it so those files stay out of git when the selected path is inside a repository.

## `.ac/` (shared across the team)

The project-scoped tree. AC creates and maintains it, and the recommended layout versions it in git; see the layouts in the table above. In this deployment the project git tracks 692 files under `.ac/` and none inside the instance dir. Unless a row says otherwise, everything here is shared, and tracked wherever `.ac/` is tracked.

### Top-level files

| Entry | What it is | Notes |
|---|---|---|
| `Context.AgentsCommander.md` | Project context template (seed scope `context:agentscommander`) | Seeded by AC |
| `Context.coordinator.md` | Orchestrator context template (seed scope `context:coordinator`) | Seeded by AC |
| `Context.coordinator.md.bak` | Previous version of the orchestrator template, kept when AC refreshes it | Written by AC on refresh |
| `.agentscommander-context-templates.json` | Seeded-template state: per-template version and content hashes | Written by AC |
| `seed-manifest.toml` | Seed manifest: inventory of the project-scoped files AC last seeded into `.ac` | Written by AC; gitignored by default; see [Seed manifest](../features/seed-manifest.md) |
| `.seed-manifest.lock` | Write lock for the seed manifest | Written by AC; gitignored |
| `.gitignore` | AC-maintained ignore rules for this tree (`room-*/`, lock files, `seed-manifest.toml`) | Written by AC at project discovery |
| `settings.50.personal.no-git.json` | Project settings: agent catalog overrides, groups, and project-level configuration | Written by AC; gitignored |
| `default.claude/`, `default.codex/` | Default config-folder masters (`default` + the tool's dotfolder) that config seed copies into replicas | Written by AC; see [Config seed](../features/config-seed.md) |
| `default.claude.archived-20260710-000519/` | Timestamped archive of a previous `default.claude` master | No writer in the current source; treat as legacy or hand-placed |
| `.vscode/`, `prueba.txt`, `wg-2-dev-rust-to-wg2-tech-lead-revised-scc87-draft-blocker.md` | Hand-created files observed in this deployment | AC neither creates, tracks, nor overwrites them |

### Directories

| Entry | What it is |
|---|---|
| `_agent_<name>/` | Agent matrix: one directory per agent, holding `Role.md`, `config.json`, `memory/`, `memory-archive/memory_YYYYMMDD_hhmmss/` (new rotated archives; container created only for non-empty memory), legacy root `memory_YYYYMMDD_hhmmss/` archives (kept in place), `plans/`, and `skills/`. See [Agent Matrix conventions](../agent-matrix-conventions.md), and see [Agent Matrix conventions §11](../agent-matrix-conventions.md#11-agent-memory-rotation-at-spawn) for how the archives are made |
| `_team_<name>/` | Team definitions: `config.json` (members, orchestrator, repos) and `conventions.md` |
| `room-<N>-<name>/` | Rooms: `__agent_<name>/` replica directories, `messaging/` (inter-agent message files), `repo-*/` [work repo](../glossary.md#work-repo) clones, `TASK*.md` briefs, and `.co-managed/` (the room's [Co-managed](../features/co-managed-rooms.md) `config.json`, `state.json`, `queue/` and advisory `lock`). `.co-managed/` is gitignored along with the rest of `room-*/`, so nothing in it enters the repository. Project-scoped and shared, but gitignored (`room-*/`) because the `repo-*` folders are their own git repositories |
| `coding-agents/` | Coding-agent catalog: AC-managed `agents.10.default.json`, optional user/team-written `agents.40.project.json`, user-owned `agents.50.personal.no-git.json`, migration sidecars `agents.migration-v1.backup.json` and `.agents.migration-v1.json`, the `.agents.10.default.json.lock` write lock, and `_seed/` (per-tool default config-folder masters). Seeded per registered project. `agents.10.default.json`, optional `agents.40.project.json` and `_seed/` are trackable under generated rules; the local file, sidecars, lock and publication temporaries are ignored (see [Managed catalog](../integrations/coding-agents.md#managed-catalog-base-local-overrides-and-migration)) |
| `competitions/` | Competition packages, one folder per competition with a `MANIFEST.md`. No writer in the current source; treat as hand-managed |
| `_loop_<id>/` | One project [Loop](../features/project-loops.md): `config.toml` holds the definition and `loop.state.no-git.json` its scheduler state (last check, pending delivery). The state file and its temporaries are ignored |

`agents.10.default.json`, the optional user-written `agents.40.project.json` and the `_seed/` masters are trackable under generated rules in `.ac/coding-agents/`; user rules may still exclude them. AC reads only the primary project's 40 patch and never writes or stages it. The exact ignored children are `agents.50.personal.no-git.json`, `agents.migration-v1.backup.json`, `.agents.migration-v1.json`, `.agents.10.default.json.lock`, `.agents.10.default.json.*.tmp`, `.agents.50.personal.no-git.json.*.tmp`, `.agents.migration-v1.backup.json.*.tmp` and `..agents.migration-v1.json.*.tmp` (the journal's own publication temporary carries the doubled leading dot because the journal file name already starts with one). AC writes them as rooted `/coding-agents/<child>` rules into the project's `.ac/.gitignore`, and the instance config directory's generated `.gitignore` applies the equivalent root-relative `coding-agents/` child rules to its tree. An ignore rule keeps a new file out of git only: it does not untrack a file git already tracks. Reads with no registered project do not create these sidecars.

## `.agentscommander_ac2/` (per-instance, never shared)

This deployment's selected machine-local application state. Never commit or share it. The inventory below reflects this adjacent-selection deployment and is cross-checked against the `src-tauri/src/` writers.

### Files

| Entry | What it is | Source |
|---|---|---|
| `settings.30.instance.no-git.json` | Per-instance settings | `config/settings.rs` |
| `settings.30.instance.no-git.json.lock` | Write lock for settings writers | `config/local_config_io.rs` |
| `settings.30.instance.no-git.backup.1.json` .. `settings.30.instance.no-git.backup.5.json` | Bounded history of previous `settings.30.instance.no-git.json` versions; slot 1 is the version the most recent save replaced, slot 5 the oldest kept. Written only when a save actually changed the file. | `config/settings.rs` |
| `settings.30.instance.no-git.pre-384-v1.json` | Settings backup taken before the settings migration | `config/settings.rs` |
| `agents.30.instance.no-git.json` | Coding agents (`agents`) and their profiles (`codingAgentProfiles`), moved out of the settings file during the file-naming migration | `config/settings.rs` |
| `naming-migration.state.no-git.json` | Journal of the one-shot file-naming migration: what it renamed and set aside. Also marks the migration done | `config/naming_migration.rs` |
| `blocking-menus.10.default.no-git.json` | Blocking-menu patterns AC ships; rewritten at start when the content differs from the binary's | `config/settings.rs` |
| `blocking-menus.50.personal.no-git.json` | User-owned blocking-menu patterns; read at start, written by AC only when the #1905 migration succeeds (once on a normal upgrade, or when a later retry succeeds after an earlier failure; never overwriting an existing entry) | `config/settings.rs` |
| `blocking-menus.20.remote.no-git.json` | Blocking-menu patterns downloaded from GitHub; written only by the startup download after the whole file passes validation, and validated again at every start | `config/settings.rs`, `update_check.rs` |
| `blocking-menus.state.no-git.json` | Time of the last remote blocking-menu download attempt; limits the download to once per 24 hours | `config/settings.rs`, `update_check.rs` |
| `sessions.json` | Session registry | `config/sessions_persistence.rs` |
| `activity.jsonl` | Activity log, see [Activity log](../features/activity-log.md) | `config/activity_log.rs` |
| `coordinator_clocks.json` | Orchestrator clock state | `config/coordinator_clocks.rs` |
| `daemon.pid` | PID of the running daemon; the CLI uses it to detect stale sessions | `config/daemon_pid.rs` |
| `master-token.txt` | CLI master token | `lib.rs` boot |
| `web-token.txt` | Web access token, separate from the master token | `lib.rs` boot |
| `app-outbox-path.txt` | Path to the current run's app outbox | `lib.rs` boot |
| `update-check.json` | Update-check cache | `update_check.rs` |
| `injected-messages.toml` | User-editable injected messages | `cli/injected_messages.rs` |
| `injected-messages.default.toml` | Reference copy of the injected-messages defaults | `cli/injected_messages.rs` |
| `.agentscommander-injected-messages.json` | Seeded state of the injected messages | `cli/injected_messages.rs` |
| `Context.root-agent.md` | Root-agent context template | `config/root_agent.rs` |
| `.agentscommander-context-templates.json` | Seeded-template state for the root-agent template | `config/seeded_context_templates.rs` |
| `.gitignore` | Ignore rules for this instance dir, for when the binary runs inside a git repo | `config/instance_gitignore.rs` |
| `api-message-bus.sqlite3` (+ `-shm`, `-wal`) | SQLite database backing the API message bus | `api/message_store.rs` |
| `app.log` | Main application log | `logging.rs` |
| `stderr.log` | Linux only: this run's stderr when it would go nowhere (desktop launcher or background start, where stderr is `/dev/null` or closed). Starts with `=== AgentsCommander stderr pid=<pid> started=<time> version=<version> ===`. Holds toolkit messages (GTK, WebKitGTK, Wayland), crash and panic output, early errors, and helper-process stderr; log lines stay in `app.log`. Not used when stderr goes to a terminal, file, pipe or journal (including `tauri dev`). No size limit, not scrubbed for secrets | `logging.rs` |
| `stderr.prev.log` | Linux only: the previous run's `stderr.log`. Only the current and previous runs are kept | `logging.rs` |
| `api-audit.log` | API audit log | `api/audit.rs` |
| `diag-raw.log`, `diag-sent.log` | Telegram Claude-watcher diagnostic captures | `telegram/claude_watcher/output.rs` |
| `telegram-bridge.log` | Telegram bridge log | telegram logging |

### Directories

| Entry | What it is |
|---|---|
| `webview-data/` | Linux and Windows: this instance's WebView data (localStorage, cache, cookies), written by the window code (`commands/window/webview_data.rs`) through the toolkit. On Windows it is the WebView2 user data folder (`webview-data\EBWebView\`). Other builds use their own config dir, so they cannot read or delete it. macOS: unchanged, the WebView keeps its default location |
| `instances/<uuid>/outbox/` | App outbox for the current run; AC removes stale instance dirs at boot |
| `coding-agents/` | Instance catalog directory. For a project it is the legacy read and migration source, and since #1318 the managed catalog is the project's `.ac/coding-agents/`. With no registered project, startup seeds or refreshes a managed catalog here (`agents.10.default.json`, the `agents.50.personal.no-git.json` stub and the lock file); it never migrates a legacy file here |
| `context-cache/` | Rendered session contexts (`ac-context-*.md`) |
| `pty-input-locks/` | PTY input serialization locks |
| `git-guard/` | Windows git guard shim (`git.cmd`, `git-guard.ps1`) that wraps git for guarded subprocesses |
| `agent-templates/` | User-defined role templates; `README.md` explains the format |
| `agency-agents_templates/` | Built-in agency role-template catalog, one folder per discipline |
| `ac-root-agent/` | Root-agent replica: `Role.md`, `AGENTS.md` (session context), `config.json`, `memory/`, `plans/`, `skills/`, `inbox/`, `outbox/`, `messaging/`, and a nested `.<stem>/` config dir with its own outbox and response folders |

## Where the seed manifest tracks seeded files

The seed manifest at `.ac/seed-manifest.toml` records the project-scoped files AC last seeded into `.ac`, one row per project-relative logical destination: the project context templates (`.ac/Context.AgentsCommander.md`, `.ac/Context.coordinator.md`) and the managed catalog publication (`.ac/coding-agents/agents.10.default.json`, scope `catalog:coding-agents`). Replica config folders are **not recorded**: since [#1480](https://github.com/mblua/AgentsCommander/issues/1480) a config-seed publication creates no rows, and a manifest written by an older build may still carry legacy `replica_config_file` rows. The catalog's user-written `agents.40.project.json`, `agents.50.personal.no-git.json` and migration sidecars are never rowed. `.seed-manifest.lock` serializes the writes. See [Seed manifest](../features/seed-manifest.md) for the schema and [Config seed](../features/config-seed.md) for what gets copied.

The manifest never tracks the selected application config dir. A public override can place that directory anywhere, including under a project tree, but it remains machine-local state outside seed-manifest ownership.

## Shared vs per-instance in one rule

- `<project>/.ac/`: shared. Version it in its own repo (recommended), track it inside a work repo, or leave it untracked; see the layouts in the table at the top of this page.
- The active selected application config directory: machine-local, never commit or share. Tokens, sessions, logs, and the coding-agent catalog live there; its path follows the selection rule above.

## Cross-references

- [Seed manifest](../features/seed-manifest.md): what AC seeds into `.ac` and how the manifest records it
- [Config seed](../features/config-seed.md): how replica config folders are seeded from the masters
- [Portable instances](../features/portable-instances.md): the config-dir rule and instance isolation
- [Settings reference](settings.md): the per-instance `settings.30.instance.no-git.json`
- [File naming convention](file-naming.md): the naming rule for config files, and the one-shot migration to it
- [Agent Matrix conventions](../agent-matrix-conventions.md): the `_agent_*` and `room-*` layout
- [Architecture map](architecture.md): where the code that manages these trees lives
