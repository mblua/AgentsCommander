# Agents Commander: Architecture Map

> Generated from codebase analysis; see the footer for the commit this map was checked against. For developers exploring the codebase or contributing changes. Maps the backend, frontend, IPC, PTY, and container layers.

---

## 1. High-Level Architecture

```mermaid
graph TB
    subgraph "Frontend (SolidJS + TypeScript, one main.tsx router)"
        MAIN["main.tsx<br/>Routes on ?window= param"]
        MAIN -->|"default"| SB["Main window<br/>Sidebar + Terminal panes"]
        MAIN -->|"detached"| DT["Detached Terminal<br/>(locked to one session)"]
        MAIN -->|"?window=resource-monitor"| RM["Resource Monitor window"]
        MAIN -->|"?window=watchers"| WA["Watchers window"]
        MAIN -->|"?window=screenshot-overlay"| SO["Screenshot overlay"]
        MAIN -->|"?window=spec-board"| SP["Spec Board window"]
        MAIN -->|"not Tauri"| BR["Browser build"]
    end

    subgraph "Shared Layer"
        IPC["shared/ipc.ts<br/>API wrappers + event listeners"]
        TRANSPORT["shared/transport.ts<br/>Tauri vs WebSocket transport"]
        TYPES["shared/types.ts<br/>Interfaces + SessionSelection union"]
        SELDEC["shared/session-selection.ts<br/>Selection decoder"]
        VOICE["shared/voice-recorder.ts<br/>Mic + Gemini"]
        SETTINGS_STORE["stores/settings.ts<br/>Global settings"]
        SHORTCUTS["shortcuts.ts<br/>Keyboard bindings"]
    end

    subgraph "Rust Backend (Tauri 2.x + tokio)"
        LIB["lib.rs<br/>App bootstrap + run()"]
        CMD["commands/<br/>IPC handlers"]
        SESS["session/<br/>SessionManager + selection"]
        PTY["pty/<br/>PtyManager, local + container backends"]
        TG["telegram/<br/>Bridge + Claude/Codex watchers"]
        PH["phone/<br/>Mailbox, inter-agent messaging"]
        CFG["config/<br/>Settings, teams, projects, seeds"]
        LOOPS["loops/<br/>Project Loops scheduler"]
        API["api/<br/>Control-plane API server"]
        RSC["resource_monitor/<br/>Process watchdog"]
        SCR["screenshot/<br/>Capture"]
        VCE["voice/<br/>Transcription"]
        WEB["web/<br/>Embedded web/WS server"]
    end

    subgraph "External"
        SHELL["Shell / Agent Process<br/>(PowerShell, Claude, Codex, Pi...)"]
        DOCKER["Docker / Podman<br/>container transport"]
        TGAPI["Telegram Bot API"]
        GEMINI["Google Gemini API"]
        APICLIENT["Control-plane API clients<br/>(containers, scripts)"]
        FS["Filesystem<br/>per-instance config + project .ac/"]
    end

    SB <-->|"invoke() / events"| CMD
    DT <-->|"invoke() / events"| CMD
    GU <-->|"invoke() / events"| CMD

    CMD --> SESS
    CMD --> PTY
    CMD --> TG
    CMD --> PH
    CMD --> CFG

    PTY <-->|"ConPTY / pipes"| SHELL
    PTY <-->|"Docker API"| DOCKER
    TG <-->|"HTTP"| TGAPI
    VOICE -->|"HTTP"| GEMINI
    API <-->|"HTTP"| APICLIENT
    CFG <-->|"JSON/TOML"| FS
    PH <-->|"JSON files"| FS

    style SB fill:#16213e,stroke:#0f3460,color:#fff
    style DT fill:#16213e,stroke:#53a8b6,color:#fff
    style CMD fill:#0f3460,stroke:#53a8b6,color:#fff
    style SHELL fill:#333,stroke:#888,color:#ccc
    style DOCKER fill:#333,stroke:#888,color:#ccc
    style TGAPI fill:#333,stroke:#0088cc,color:#ccc
    style GEMINI fill:#333,stroke:#d97706,color:#ccc
    style FS fill:#333,stroke:#888,color:#ccc
```

---

## 2. Rust Backend Modules

```mermaid
graph LR
    subgraph "lib.rs: App Bootstrap"
        BOOTSTRAP["State init<br/>Window creation<br/>Command registration<br/>Session restore"]
    end

    subgraph "commands/ (IPC handlers)"
        C_SESSION["session.rs<br/>create, destroy, switch, rename,<br/>list, selection, restore"]
        C_PTY["pty.rs<br/>pty_write, pty_resize"]
        C_CONFIG["config.rs<br/>get/update_settings, save_debug_logs"]
        C_TELEGRAM["telegram.rs<br/>attach, detach, list_bridges, send_test"]
        C_WINDOW["window.rs<br/>detach_terminal, close_detached"]
        C_REPOS["repos.rs<br/>search_repos"]
        C_VOICE["voice.rs<br/>voice_transcribe"]
        C_ACD["ac_discovery.rs<br/>branch/repo discovery"]
        C_TASK["task.rs<br/>TASK.md ops"]
        C_LOOPS["loops.rs<br/>Project Loop ops"]
        C_RESMON["resource_monitor.rs<br/>snapshot + thresholds"]
        C_SCR["screenshot.rs<br/>window capture"]
        C_SPEC["spec_board.rs<br/>Spec Board ops"]
        C_ENT["entity_creation.rs<br/>agents, teams, rooms"]
        C_AGENT["agent_creator.rs<br/>New Agent flows"]
        C_TEMPL["role_templates.rs<br/>role-template picker"]
        C_PROJSET["project_settings.rs<br/>per-project settings"]
        C_NONSTOP["non_stop.rs<br/>non-stop mode"]
        C_CM["co_managed.rs<br/>get, set_enabled, effective_state"]
        C_WGDEL["wg_delete_diagnostic.rs<br/>room delete diagnostics"]
        C_TEST["testability.rs<br/>test-only bridges"]
    end

    subgraph "session/"
        S_MGR["manager.rs<br/>SessionManager + selection state"]
        S_SESS["session.rs<br/>Session struct, SessionInfo"]
        S_SEL["selection.rs<br/>Selection contract, epoch, revision"]
        S_AC["auto_close.rs<br/>idle auto-close"]
        S_PROF["profile.rs<br/>profile resolution"]
    end

    subgraph "pty/"
        P_MGR["manager.rs<br/>PtyManager, spawn/write/resize/kill"]
        P_BE["backend.rs<br/>local vs container transport"]
        P_LOCAL["local_backend.rs<br/>ConPTY/pipes"]
        P_CONT["container_backend.rs<br/>Docker transport"]
        P_IDLE["idle_detector.rs<br/>2.5s silence → idle"]
        P_GIT["git_watcher.rs<br/>5s branch poll"]
        P_INJ["inject.rs<br/>logical clear + exact PTY input"]
        P_WATCH["watchers/<br/>context-scrape watchers"]
        P_SNAP["terminal_snapshot.rs<br/>viewport snapshots"]
    end

    subgraph "telegram/"
        T_MGR["manager.rs<br/>TelegramBridgeManager"]
        T_BRIDGE["bridge.rs<br/>output_task (vt100 pipeline)<br/>poll_task (getUpdates)"]
        T_API["api.rs<br/>send_message, get_updates"]
        T_WATCH["claude_watcher.rs, codex_watcher.rs"]
        T_REDACT["redact.rs<br/>secret redaction"]
    end

    subgraph "phone/"
        PH_TYPES["types.rs<br/>OutboxMessage, PTY-input protocol"]
        PH_MAIL["mailbox.rs<br/>per-session authorization"]
        PH_MSG["messaging.rs<br/>message pump"]
    end

    subgraph "capture/ (#2232 Co-managed, all leaves)"
        CAP_REC["record.rs<br/>CapturedRecord, provider_final,<br/>turn_identified"]
        CAP_KERNEL["key.rs, registry.rs<br/>consumption keys, per-session owners"]
        CAP_SINK["sink.rs, state.rs<br/>CaptureSlot, epochs, watermark,<br/>budget, abstain reasons"]
        CAP_ARMED["armed.rs<br/>one AtomicBool per session,<br/>read lock-free at the idle edge"]
        CAP_TURN["turn_codex.rs<br/>Codex turn-boundary state machine"]
        CAP_CAT["catalog.rs<br/>user category catalog,<br/>four destinations"]
        CAP_JEV["jev.rs<br/>the single typed Jev call"]
        CAP_SEC["secrets.rs<br/>pre-egress secret detector"]
    end

    subgraph "config/"
        CFG_CM["co_managed.rs<br/>per-room config.json,<br/>CoManagedState, OffReason (leaf)"]
        CFG_SET["settings.rs<br/>AppSettings, load/save JSON"]
        CFG_TEAMS["teams.rs<br/>team discovery, FQNs, routing"]
        CFG_PROJ["projects.rs<br/>dual-path project registry"]
        CFG_SEED["seed_manifest.rs, config_seed.rs<br/>seeding"]
        CFG_PERSIST["sessions_persistence.rs<br/>snapshot/restore"]
        CFG_ROOT["root_agent.rs<br/>Root Agent layout"]
    end

    subgraph "Other daemon subsystems"
        O_LOOPS["loops/<br/>cron scheduler + delivery"]
        O_API["api/<br/>control-plane server, auth, audit"]
        O_RES["resource_monitor/<br/>watchdog"]
        O_SCR["screenshot/<br/>capture"]
        O_VCE["voice/<br/>tracker"]
        O_WEB["web/<br/>embedded server + WS broadcast"]
    end

    BOOTSTRAP --> C_SESSION
    BOOTSTRAP --> C_PTY
    BOOTSTRAP --> C_CONFIG
    BOOTSTRAP --> C_TELEGRAM
    BOOTSTRAP --> C_WINDOW

    C_SESSION --> S_MGR
    C_SESSION --> P_MGR
    C_SESSION --> T_MGR
    C_SESSION --> CFG_PERSIST
    C_PTY --> P_MGR
    C_CONFIG --> CFG_SET
    C_TELEGRAM --> T_MGR
    C_WINDOW --> S_MGR
    C_REPOS --> CFG_SET

    T_MGR --> T_BRIDGE
    T_BRIDGE --> T_API
    P_MGR --> P_IDLE
    P_MGR --> P_BE
    P_BE --> P_LOCAL
    P_BE --> P_CONT
    P_MGR --> T_MGR

    T_WATCH --> CAP_REC
    CAP_REC --> CAP_SINK
    CAP_SINK --> CAP_ARMED
    BOOTSTRAP --> CAP_SINK
    BOOTSTRAP --> CAP_JEV
    BOOTSTRAP --> CAP_SEC
    BOOTSTRAP --> PH_MSG
    C_CM --> CFG_CM

    style BOOTSTRAP fill:#e94560,stroke:#fff,color:#fff
    style C_SESSION fill:#0f3460,stroke:#53a8b6,color:#fff
    style C_PTY fill:#0f3460,stroke:#53a8b6,color:#fff
    style C_CONFIG fill:#0f3460,stroke:#53a8b6,color:#fff
    style C_TELEGRAM fill:#0f3460,stroke:#53a8b6,color:#fff
    style C_WINDOW fill:#0f3460,stroke:#53a8b6,color:#fff
    style O_LOOPS fill:#533483,stroke:#fff,color:#fff
    style O_API fill:#533483,stroke:#fff,color:#fff
```

### 2.1 The `capture::*` layering rule (#2232)

> Every `capture::*` module must have zero paths into the pre-existing module cycle. The
> transcript watchers sit downstream of that cycle; giving a `capture::*` module a path
> back into it would pull the watchers into the cycle. The effect side lives in modules
> that are already inside it, and the supervisor in `lib.rs` bridges the two by calling
> **down** into the leaves. A second, independent gate,
> `src-tauri/tests/claude_watcher_layering/main.rs`, equality-pins the Claude watcher's
> dependency set, so any new watcher arc must be recorded there deliberately.

Data flows one way: watcher → leaf sink → supervisor in `lib.rs` → effect inside the cycle. `config::co_managed` and `capture::catalog`, `capture::jev` and `capture::secrets` are leaves for the same reason, and none of them may name the `phone`, `session` or `commands` subtrees, or `config::settings` and `config::teams`.

### 2.2 Declared Co-managed behaviour differences

For what Co-managed is and how a user configures it, see [Co-managed rooms](../features/co-managed-rooms.md). The differences below are deliberate, so an operator is not surprised:

- **Claude rotation backfill is not routed**, although the Telegram bridge sends it. A legitimate first turn after a transcript rotation can be suppressed.
- **Attaching over a live reader discards the pending buffer**, so the Telegram chat loses up to 2 s of pre-attach text.
- **The origin suffix can make a deep-room pointer not fit.** Composing it lengthens the sender, and an over-long pointer is **rejected with a visible reason**, never truncated.
- **`messaging/` grows by up to one file per orchestrator turn**, and nothing is auto-deleted, matching current behaviour for every other message.

---

## 3. Frontend Components

### 3.1 Main Window (sidebar + terminal)

```mermaid
graph TD
    MA["App.tsx<br/>Root: events, shortcuts,<br/>settings, bridge subs"]

    MA --> PP["ProjectPanel.tsx<br/>Projects, rooms, replicas → SessionItem"]
    MA --> WR["RoomGroupRail.tsx<br/>Room groups and raise-hand indicators"]
    MA --> AB["ActionBar.tsx<br/>Project creation + Settings gear"]

    PP --> SI["SessionItem.tsx<br/>Status dot, name (inline rename)<br/>git branch, shell path, mic,<br/>detach, telegram, close"]

    AB --> SM["SettingsModal.tsx<br/>tabs: General, Coding Agents,<br/>Resources, Watchers, Integrations"]
    SI --> OA["OpenAgentModal.tsx<br/>Repo search → Agent picker → launch"]

    subgraph "Sidebar Stores"
        SS["stores/sessions.ts<br/>session rows + selection state"]
        BS["stores/bridges.ts<br/>bridges[]"]
        PS["stores/project.ts<br/>project/room trees"]
    end

    MA --> SS
    MA --> BS
    MA --> PS
    SI --> SS
    SI --> BS

    style MA fill:#16213e,stroke:#0f3460,color:#fff
    style SM fill:#533483,stroke:#fff,color:#fff
    style SI fill:#0f3460,stroke:#53a8b6,color:#fff
```

### 3.2 Terminal Pane

```mermaid
graph TD
    TA["App.tsx<br/>Selection reconciliation,<br/>detached mode support"]

    TA --> TTB["Titlebar.tsx<br/>Session name, shell,<br/>DETACHED badge, zoom"]
    TA --> TV["TerminalView.tsx<br/>xterm.js, WebGL addon, FitAddon<br/>multi-session container"]
    TA --> SB["StatusBar.tsx<br/>Launch command, mic button,<br/>clear input, watchers"]
    TA --> LP["LastPrompt.tsx<br/>Last command per session"]
    TA --> WT["WorkgroupTask.tsx<br/>TASK.md title/status"]

    subgraph "Store"
        TS["stores/terminal.ts<br/>selection order, connection<br/>generation, live activeSessionId"]
    end

    TA --> TS
    TV --> TS

    style TA fill:#16213e,stroke:#0f3460,color:#fff
    style TV fill:#e94560,stroke:#fff,color:#fff
    style SB fill:#0f3460,stroke:#53a8b6,color:#fff
```

### 3.3 Shared Layer

```mermaid
graph LR
    subgraph "shared/"
        TYPES["types.ts<br/>Session, AppSettings, AgentConfig,<br/>Team, BridgeInfo, SessionSelection..."]

        IPC["ipc.ts<br/>SessionAPI, PtyAPI, SettingsAPI,<br/>TelegramAPI, VoiceAPI, WindowAPI,<br/>+ event listeners"]

        TRANSPORT["transport.ts<br/>transport-tauri.ts / transport-ws.ts<br/>invoke + event multiplexing"]

        SELDEC["session-selection.ts<br/>Runtime decoder for untrusted<br/>selection hydration and events"]

        VOICE["voice-recorder.ts<br/>MediaRecorder → Gemini<br/>→ PTY write"]

        CONSOLE["console-capture.ts<br/>Monkey-patch console<br/>500 entries buffer"]

        SSTORE["stores/settings.ts<br/>Global settings signal"]

        SHORTS["shortcuts.ts<br/>Ctrl+Shift+W/R"]
    end

    IPC --> TYPES
    IPC --> TRANSPORT
    SELDEC --> TYPES
    VOICE --> IPC
    SSTORE --> IPC

    style TYPES fill:#533483,stroke:#fff,color:#fff
    style IPC fill:#533483,stroke:#fff,color:#fff
    style TRANSPORT fill:#533483,stroke:#fff,color:#fff
    style VOICE fill:#0f3460,stroke:#53a8b6,color:#fff
```

---

## 4. IPC Contract: Command Modules

Rust handlers live in `src-tauri/src/commands/`; the frontend invokes them through `shared/ipc.ts`, which routes over a Tauri or WebSocket transport. The table maps each frontend API area to its Rust module and names representative commands; it is not an exhaustive command list.

| Frontend API area | Rust handler | Examples |
|---|---|---|
| SessionAPI | `commands/session.rs` | `create_session`, `destroy_session`, `switch_session`, `rename_session`, `list_sessions`, `get_active_session` (selection hydration) |
| PtyAPI | `commands/pty.rs` | `pty_write`, `pty_resize` |
| SettingsAPI | `commands/config.rs` | `get_settings`, `update_settings`, `save_debug_logs` |
| AgentUpdateAPI | `commands/config.rs` | `get_agent_update_status`, `agent_update_answer`, `get_agent_update_overview` |
| ReposAPI | `commands/repos.rs` | `search_repos` |
| TelegramAPI | `commands/telegram.rs` | `attach_telegram`, `detach_telegram`, `list_bridges`, `send_test` |
| WindowAPI | `commands/window.rs` | `detach_terminal`, `close_detached_terminal` |
| VoiceAPI | `commands/voice.rs` | `voice_transcribe` |
| AcDiscoveryAPI | `commands/ac_discovery.rs` | branch/repo discovery events |
| TaskAPI | `commands/task.rs` | `TASK.md` read/update |
| LoopAPI | `commands/loops.rs` | Project Loop CRUD + state |
| ResourceMonitorAPI | `commands/resource_monitor.rs` | process snapshot, thresholds |
| ScreenshotAPI | `commands/screenshot.rs` | window capture |
| SpecBoardAPI | `commands/spec_board.rs` | spec board CRUD |
| EntityAPI | `commands/entity_creation.rs`, `commands/agent_creator.rs` | agents, teams, rooms |
| RoleTemplateAPI | `commands/role_templates.rs` | role-template picker |
| ProjectSettingsAPI | `commands/project_settings.rs` | per-project settings |
| NonStopAPI | `commands/non_stop.rs` | non-stop mode |
| CoManagedAPI | `commands/co_managed.rs` | `co_managed_get`, `co_managed_set_enabled`, `co_managed_effective_state` |
| ContextHistoryAPI | `commands/context_history.rs` | `get_context_history_report`, `get_context_history_agent_detail` |
| BlackBoxAPI | `commands/ipc_blackbox.rs` | `ipc_blackbox_report`, `ipc_blackbox_enabled` |
| QuitAPI | `commands/quit_gate.rs` | `quit_gate_register`, `quit_gate_resolve` |
| SessionAPI | `commands/session_warnings.rs` | `drain_session_warnings` |
| WebBrowserAPI | `commands/web_browser.rs` | `web_browser_show`, `web_browser_navigate` |
| internal | `commands/codex_resolver.rs` | Codex session-file resolver helpers; no Tauri commands |
| internal | `commands/phone.rs` | Mailbox and PTY host adapters; no Tauri commands |
| internal | `commands/web.rs` | WebSocket operation adapters; no Tauri commands |
| internal | `commands/wg_delete_diagnostic.rs` | Delete-blocker diagnostic helpers; no Tauri commands |
| TestabilityAPI | `commands/testability.rs` | test-only bridges and resets |

---

## 5. Events: Backend to Frontend

```mermaid
graph LR
    subgraph "Rust emits"
        E1["pty_output<br/>{sessionId, data}"]
        E2["session_created<br/>{SessionInfo}"]
        E3["session_destroyed<br/>{id}"]
        E4["session_switched<br/>{SessionSelection}<br/>authoritative"]
        E5["session_renamed<br/>{id, name}"]
        E6["session_idle / session_busy<br/>{id}<br/>session_idle also carries {comanaged}"]
        E7["last_prompt<br/>{sessionId, text}"]
        E8["pty_input_status<br/>{sessionId, status}"]
        E9["telegram_bridge_attached / detached / error / warning"]
        E10["telegram_incoming<br/>{sessionId, text, from}"]
        E11["session_context<br/>{context usage}"]
        E12["coding_agent_profiles_updated<br/>profile_selection_updated"]
        E13["workgroup_task_updated"]
        E14["spec_board_changed / conflict / file_missing"]
        E15["ac_discovery_branch_updated"]
        E16["log_level_changed, npm_update_available"]
        E17["session_comanaged_state<br/>{id, active, reason}"]
    end

    subgraph "Frontend listeners"
        L1["TerminalView<br/>→ xterm.js write"]
        L2["App<br/>→ sessionsStore"]
        L3["App<br/>→ selection reconciliation"]
        L4["LastPrompt<br/>→ command display"]
        L5["SessionItem<br/>→ bridge indicator"]
    end

    E1 --> L1
    E2 --> L2
    E3 --> L2
    E4 --> L2
    E4 --> L3
    E5 --> L2
    E6 --> L2
    E7 --> L4
    E9 --> L5
    E10 --> L5
```

### 5.0 Co-managed events (#2232)

`session_idle`'s payload is `{ id: string, comanaged: boolean }`. The added field is **additive**, so an older listener is unaffected. It carries the decision in the idle event itself, rather than in a second, later event, because `session_idle` is emitted synchronously first and any later event would paint `waiting` and then red.

`session_comanaged_state`, payload `{ id: string, active: boolean, reason: string | null }`, carries only the transitions that do **not** coincide with the idle edge: the cycle ending, and a record arriving while the session is already idle. It is emitted to every window.

### 5.1 Authoritative session selection contract

`session_switched` is the only authoritative selection event for the central pane. Native Tauri windows and WebSocket clients receive the same stored payload. The `get_active_session` command returns that same payload for hydration, despite retaining its older command name.

The complete Rust and TypeScript wire contract is:

```ts
export type SessionSelectionMode = "none" | "live" | "dormant";

export type SessionSelectionCause =
  | { source: "initialHydration"; userInitiated: false; mode: "none" }
  | { source: "sessionCreated"; userInitiated: boolean; mode: "live" }
  | { source: "userSwitch"; userInitiated: true; mode: "live" | "dormant" }
  | { source: "manualClose"; userInitiated: true; mode: "live" | "none" }
  | { source: "autoClose"; userInitiated: false; mode: "none" }
  | { source: "restart"; userInitiated: boolean; mode: "live" | "none" }
  | { source: "restore"; userInitiated: false; mode: "live" | "dormant" | "none" }
  | { source: "detach"; userInitiated: true; mode: "live" | "none" }
  | { source: "attach"; userInitiated: true; mode: "live" | "dormant" }
  | { source: "spawnRollback"; userInitiated: false; mode: "none" }
  | { source: "resourceMonitor"; userInitiated: boolean; mode: "none" }
  | { source: "backgroundCleanup"; userInitiated: false; mode: "none" }
  | { source: "livenessReconcile"; userInitiated: false; mode: "dormant" | "none" };

export type SessionSelectionSource = SessionSelectionCause["source"];

interface SessionSelectionOrder {
  epoch: string;
  revision: number;
}

type SessionSelectionBase = SessionSelectionOrder & SessionSelectionCause;

export type SessionSelection =
  | (SessionSelectionBase & {
      mode: "none";
      id: null;
      status: null;
      hasPty: false;
      detached: false;
      displayable: false;
    })
  | (SessionSelectionBase & {
      mode: "live";
      id: string;
      status: "active";
      hasPty: true;
      detached: false;
      displayable: true;
    })
  | (SessionSelectionBase & {
      mode: "dormant";
      id: string;
      status: { exited: number };
      hasPty: boolean;
      detached: false;
      displayable: false;
    });
```

The source contract is exact:

| `source` | Allowed modes | Allowed `userInitiated` |
|---|---|---|
| `initialHydration` | `none` at revision 0 only | `false` |
| `sessionCreated` | `live` | Trusted create intent |
| `userSwitch` | `live`, `dormant` | `true` |
| `manualClose` | `live`, `none` | `true` |
| `autoClose` | `none` | `false` |
| `restart` | `live`, `none` | Trusted restart intent |
| `restore` | `live`, `dormant`, `none` | `false` |
| `detach` | `live`, `none` | `true` |
| `attach` | `live`, `dormant` | `true` |
| `spawnRollback` | `none` | `false` |
| `resourceMonitor` | `none` | `true` for a user kill; `false` for a watchdog kill; app shutdown does not emit |
| `backgroundCleanup` | `none` | `false` |
| `livenessReconcile` | `dormant`, `none` | `false` |

All ten fields are required. `epoch` and every non-null `id` are canonical UUID strings, `revision` is a nonnegative safe integer, and an exited status contains a signed 32-bit code. `live` is the only displayable mode and the only mode that may carry status `"active"`. `dormant` preserves the selected record's exit code and reports its actual PTY snapshot, normally `false`, for sidebar continuity and wake guidance. It cannot route terminal input, resize, snapshots, voice, or task actions. `none` clears the central selection. Source, mode, and `userInitiated` must match the table and union above.

The manager creates one nonempty UUID `epoch` with its initial state and owns it for the backend process lifetime. It also owns the process-local `revision`. Each material selection commit increments the revision exactly once; a no-op does not increment or emit. A restarted backend creates a new epoch and a new revision domain. Commands, Tauri event delivery, and WebSocket delivery serialize this stored state but never create or advance an epoch or revision.

### 5.2 Hydration, reconnect, and stale data

The frontend calls `SessionAPI.getSelection()`, which invokes `get_active_session` as `unknown` and passes the result through `decodeSessionSelection`. `onSessionSwitched` uses the same decoder before invoking a consumer. The decoder constructs a normalized object and rejects malformed keys, values, and source-mode combinations before they can mutate a store.

Terminal and sidebar consumers register the selection listener before hydration. WebSocket consumers also track a local connection generation. They apply these ordering rules:

1. Check the captured connection generation before the epoch or revision. A disconnect immediately suspends live routing and display state.
2. Within one epoch, accept only a strictly newer revision during normal reconciliation.
3. Accept any revision from a new, nonretired epoch, and retire the previous epoch. Never accept a retired epoch again.
4. Allow an equal epoch and revision only once for the exact current-generation reconnect hydration that is still awaited. A newer event cancels that permission.
5. Reserve an accepted generation, epoch, revision, mode, and ID before awaiting session metadata. A late hydration or list result cannot overwrite a newer selection.

An exact `selectionCoordinatorBusy` hydration failure schedules one current-generation capped-backoff retry. A selection event, disconnect, replacement generation, or component disposal cancels that retry. Other malformed or failed hydration leaves the consumer in its safe neutral state.

### 5.3 `session_destroyed` does not select

`session_destroyed` reports lifecycle disposal only. Consumers use it to dispose the matching xterm cache and close a matching locked detached window. If its ID matches the writable central binding, the terminal also safety-suspends that binding immediately because the destroy event arrives before the final selection event.

The destroy handler never calls selection hydration, derives a fallback, or chooses a replacement. A later authoritative `session_switched` payload or reconnect hydration alone decides whether the central pane becomes `none`, `live`, or `dormant`.

---

## 6. Data Flows

### 6.1 Session Lifecycle

```mermaid
sequenceDiagram
    participant U as User
    participant SB as Sidebar
    participant CMD as commands/session.rs
    participant SM as SessionManager
    participant PM as PtyManager
    participant TM as Terminal

    U->>SB: Choose a repository and agent in OpenAgentModal
    SB->>CMD: invoke("create_session")
    CMD->>SM: Prepare pending session record
    CMD->>PM: spawn(manager, backend_kind, spec)
    PM->>PM: Delegate to local or container backend
    Note over PM: Local backend opens PTY and starts reader thread
    CMD-->>SB: emit("session_created")
    CMD-->>TM: emit("session_created")
    SB->>SB: sessionsStore.addSession()
    opt Creation changes canonical selection
        CMD-->>SB: emit("session_switched", SessionSelection)
        CMD-->>TM: emit("session_switched", SessionSelection)
        SB->>SB: Apply authoritative selection
        TM->>TM: Reconcile and bind the live selection
    end
```

### 6.2 Terminal I/O

```mermaid
sequenceDiagram
    participant XT as xterm.js
    participant IPC as PtyAPI
    participant PM as PtyManager
    participant SHELL as Shell Process

    Note over XT,SHELL: User types
    XT->>IPC: onData → PtyAPI.write(sessionId, bytes)
    IPC->>PM: pty_write command
    PM->>SHELL: writer.write_all(bytes)

    Note over XT,SHELL: Shell produces output
    SHELL->>PM: PTY read loop: reader.read()
    PM->>PM: idle_detector.record_activity()
    PM-->>XT: emit("pty_output", {sessionId, data})
    XT->>XT: terminal.write(data)
```

### 6.3 Telegram Bridge Pipeline

```mermaid
sequenceDiagram
    participant PTY as PTY Read Loop
    participant CH as mpsc channel
    participant VT as vt100 Parser
    participant RT as RowTracker
    participant CF as AgentFilter (Claude/Codex)
    participant TG as Telegram API

    PTY->>CH: try_send(data)
    CH->>VT: process(bytes)
    VT->>RT: update_from_screen()
    Note over RT: Per-row stability tracking
    RT->>RT: Row stable 800ms+?
    RT->>CF: harvest_stable(filter)
    CF->>CF: Reject spinners, chrome,<br/>box-drawing, low-alpha
    CF-->>TG: send_message(clean_text)
    Note over TG: Chunk at 4000 chars<br/>rate-limited
```

Claude and Codex each have a dedicated watcher (`telegram/claude_watcher.rs`, `codex_watcher.rs`) that filters screen rows for that agent's terminal chrome. Antigravity and Pi use the generic PTY path.

### 6.4 Voice-to-Text

```mermaid
sequenceDiagram
    participant U as User
    participant MIC as MediaRecorder
    participant VR as voice-recorder.ts
    participant GM as Gemini API
    participant PTY as PtyAPI

    U->>MIC: Press mic button
    MIC->>MIC: getUserMedia → start()
    Note over MIC: Audio level monitoring
    U->>MIC: Release button
    MIC->>VR: onstop → Blob → ArrayBuffer
    VR->>GM: VoiceAPI.transcribe(bytes, mime)
    GM-->>VR: Transcribed text
    VR->>PTY: PtyAPI.write(sessionId, text)
```

---

## 7. State Management

### 7.1 Rust Managed State

```mermaid
graph TD
    subgraph "Tauri .manage() / OnceLock"
        SM["SessionManager<br/>Arc + async lock"]
        PM["PtyManager<br/>Arc + mutex"]
        TBM["TelegramBridgeManager<br/>Arc + async mutex"]
        SETT["SettingsState<br/>Arc + async RwLock"]
        DET["DetachedSessions<br/>Arc + mutex set"]
        API["API dispatcher + registry<br/>control-plane"]
        LOOPS["Loops scheduler state"]
        RES["ResourceMonitor registry"]
    end

    subgraph "Shared (not managed)"
        OSM["OutputSenderMap<br/>PTY read → Telegram bridge"]
        AHL["AppHandle via OnceLock<br/>For native thread callbacks"]
        IDLE["IdleDetector<br/>Arc, inner mutex"]
        GW["GitWatcher<br/>Arc, polls every 5s"]
    end

    PM -.->|"shares"| OSM
    TBM -.->|"shares"| OSM
    PM -.->|"uses"| IDLE
    PM -.->|"uses"| GW

    style SM fill:#0f3460,stroke:#53a8b6,color:#fff
    style PM fill:#0f3460,stroke:#53a8b6,color:#fff
    style TBM fill:#0f3460,stroke:#53a8b6,color:#fff
    style SETT fill:#0f3460,stroke:#53a8b6,color:#fff
    style OSM fill:#e94560,stroke:#fff,color:#fff
```

### 7.2 Frontend State

```mermaid
graph TD
    subgraph "Sidebar Stores"
        SS["sessions.ts<br/>session rows + selection state"]
        BS["bridges.ts<br/>bridges[]"]
        PS["project.ts / project-refresh.ts<br/>project, room, replica trees"]
        CS["coding-agents.ts, clock.ts,<br/>team-idle-watcher.ts, ..."]
    end

    subgraph "Terminal Store"
        TS["terminal.ts<br/>selection order, connection<br/>generation, live activeSessionId"]
    end

    subgraph "Global"
        GS["settings.ts<br/>AppSettings signal"]
        VR["voice-recorder.ts<br/>recordingId, processing, error, level"]
        TST["toasts.ts<br/>toast host"]
    end

    style SS fill:#16213e,stroke:#0f3460,color:#fff
    style BS fill:#16213e,stroke:#0f3460,color:#fff
    style TS fill:#16213e,stroke:#0f3460,color:#fff
    style GS fill:#533483,stroke:#fff,color:#fff
    style VR fill:#533483,stroke:#fff,color:#fff
```

---

## 8. Persistence: Files on Disk

The diagrams below name runtime files and directories, rather than checked-in source files.

The current `main` source selects the application config directory once at runtime: a nonblank public override wins; otherwise an executable without an underscore suffix uses `$HOME/.agentscommander`, and an executable with an underscore suffix uses only its successfully probed adjacent candidate, never the home directory. A conclusively unwritable candidate stops startup with a message that says to move the executable to a writable folder or set `AGENTSCOMMANDER_CONFIG_DIR`; an indeterminate write result also stops startup, with a message that says to set `AGENTSCOMMANDER_CONFIG_DIR`. `v0.33.0` is the first release with this resolver. `v0.30.3` immediately selects a derivable adjacent path and has none of those public override, marker, or probe branches. A renamed binary is isolated only when its exact version selects a distinct path. See [Directory layout](directory-layout.md#the-config-dir-selection-rule) for the full versioned contract.

```mermaid
graph TD
    subgraph "Active selected application config dir"
        SETTINGS["settings.30.instance.no-git.json<br/>Shell, bots,<br/>voice config, window prefs<br/>(coding agents: agents.30.instance.no-git.json)"]
        SESSIONS["sessions.json<br/>Session registry<br/>for restore on startup"]
        MASTER["master-token.txt<br/>host credential"]
        INJECTED["injected-messages.toml<br/>+ .default.toml"]
        LOG["app.log, harness.log,<br/>activity.jsonl"]
        DAEMON["daemon.pid<br/>stale-session detection"]
    end

    subgraph "Per-project .ac/ root"
        AGENTS["_agent_&lt;id&gt;/<br/>Role.md + memory/plans/skills"]
        TEAMS["_team_&lt;name&gt;/<br/>config.json"]
        WGS["room-&lt;N&gt;-&lt;team&gt;/<br/>__agent_* replicas, repo-*,<br/>messaging/, TASK.md"]
        CM[".co-managed/<br/>config.json, state.json,<br/>queue/, lock"]
        LOOPS["_loop_&lt;id&gt;/config.toml"]
        SEED["seed-manifest.toml,<br/>.gitignore sweep"]
    end

    TEAMS -->|"roster"| WGS
    AGENTS -->|"replicated into"| WGS
    WGS -->|"per-room Co-managed"| CM

    style SETTINGS fill:#0f3460,stroke:#53a8b6,color:#fff
    style TEAMS fill:#e94560,stroke:#fff,color:#fff
    style WGS fill:#533483,stroke:#fff,color:#fff
```

Inter-agent messaging is file-based: senders write Markdown into `<room>/messaging/` and the daemon mailbox delivers it to the recipient's session PTY.

`<room-root>/.co-managed/` holds the per-room Co-managed state (#2232): `config.json` (the `enabled` flag and `catalogPath`), `state.json` (per-file epochs and fingerprints, watermark, cut, budget), `queue/` (the provenance queue) and one advisory `lock` file governing config and state. The flag dies with the room, and `room-*/` is gitignored, so nothing here enters the repository.

---

## 9. Threading Model

```mermaid
graph TD
    subgraph "std::thread (native)"
        T1["PTY Read Loop<br/>(1 per session)<br/>Blocking read → emit"]
        T2["IdleDetector Watcher<br/>(1 global)<br/>500ms poll loop"]
        T3["GitWatcher<br/>(1 global)<br/>5s poll"]
        T4["Resource watchdog<br/>process sampling"]
    end

    subgraph "tokio async tasks"
        T5["Telegram Output Task<br/>(1 per bridge)<br/>vt100 pipeline → send"]
        T6["Telegram Poll Task<br/>(1 per bridge)<br/>Long-poll getUpdates"]
        T7["Loops scheduler<br/>cron ticks + delivery"]
        T8["API server<br/>control-plane HTTP"]
        T9["All Tauri Commands<br/>async fn handlers"]
    end

    subgraph "Synchronization"
        M1["std::Mutex<br/>PtyManager, OutputSenderMap,<br/>IdleDetector, DetachedSessions"]
        M2["async RwLock<br/>SessionManager, AppSettings"]
        M3["async Mutex<br/>TelegramBridgeManager"]
    end

    T1 -->|"lock()"| M1
    T2 -->|"lock()"| M1
    T5 -->|"lock()"| M1
    T9 -->|".await"| M2
    T9 -->|".await"| M3

    style T1 fill:#e94560,stroke:#fff,color:#fff
    style T2 fill:#e94560,stroke:#fff,color:#fff
    style T3 fill:#e94560,stroke:#fff,color:#fff
    style T5 fill:#0f3460,stroke:#53a8b6,color:#fff
    style T6 fill:#0f3460,stroke:#53a8b6,color:#fff
    style T9 fill:#0f3460,stroke:#53a8b6,color:#fff
```

---

## 10. File Index

### Rust Backend (`src-tauri/src/`)

| File | Purpose |
|------|---------|
| `main.rs` | Thin shim → `lib::run()` |
| `lib.rs` | Module declarations, app adapters and delegation to the desktop entry |
| `app_run.rs` | Desktop app entry, managed state and Tauri builder |
| `app_state.rs` | Shared Tauri state types |
| `cleanup_diagnostics.rs` | Durable evidence for the individual reaper |
| `co_managed.rs` | Co-managed supervisor |
| `context_history.rs` | Context-history records, validation and child modules |
| `debug_logs.rs` | Textual debug log dump |
| `events.rs` | Frontend event delivery adapters |
| `filesystem.rs` | Filesystem operations for configuration, sessions and user documents |
| `history_runtime.rs` | Bounded context-change capture and serial history writers |
| `process.rs` | Process helpers for agents, Docker, Git, GitHub, harnesses and the host |
| `pty_input.rs` | Shared forbidden terminal-input scalar policy |
| `pty_wiring.rs` | Adapters connecting scraper, quota and watcher engines to PTYs |
| `quit_gate.rs` | Quit consent coordination for windows with unsaved work |
| `reader_demand.rs` | Room reader-demand re-raise tick |
| `repos.rs` | Repository path and name helpers |
| `restore.rs` | Startup restore decisions and task |
| `spec_board.rs` | Persisted spec board paths and formats |
| `startup.rs` | Startup preflight, config naming migration and app outbox |
| `web_server.rs` | Web and API server lifecycle handles |
| `window.rs` | Main-window geometry helpers |
| `errors.rs` | `AppError` enum (thiserror) |
| `path_identity.rs`, `path_utils.rs` | Path canonicalization, identity helpers |
| `logging.rs` | Logger setup, live log-level control |
| `shutdown.rs` | Ordered daemon shutdown |
| `update_check.rs` | npm publish version check |
| `agent_update.rs`, `agent_version.rs` | Startup coding-agent update pass, gate and prompt answer flow; installed-version probe engine and cache (#1551) |
| `session/session.rs` | `Session`, `SessionInfo`, `SessionStatus` structs |
| `session/manager.rs` | `SessionManager`: records, stable order, pending creates, canonical selection state |
| `session/selection.rs` | Selection contract, coordinator, eligibility policy, process epoch, revision, publication |
| `session/profile.rs` | Coding-agent profile resolution per session |
| `session/auto_close.rs` | Idle auto-close clock |
| `session/context_alerts.rs`, `session/warnings.rs` | Context alerts, session warnings |
| `session/remote_alerts.rs` | Resolves the room orchestrator and delivers remote-activity notices into it; delivery lives here, beside `session/context_alerts.rs`, deliberately not in `pty/` |
| `session/purge_guard.rs` | `purge-room` busy gate |
| `pty/manager.rs` | `PtyManager`: spawn, read loop, write, resize, kill |
| `pty/backend.rs` | Local vs container transport selection |
| `pty/local_backend.rs` | ConPTY/pipes backend |
| `pty/container_backend.rs` | Docker container transport |
| `pty/container_runtime.rs`, `docker_runtime.rs` | Container runtime discovery |
| `pty/container_credentials.rs`, `container_tokens.rs`, `container_paths.rs`, `container_repos.rs` | Container credential/token/path/repo plumbing |
| `pty/idle_detector.rs` | 2.5s silence detection (default), idle/busy events |
| `pty/git_watcher.rs` | 5s branch polling via `git rev-parse` |
| `pty/remote_watcher.rs` | Remote-activity sweeper: produces and emits per-repo CI and branch-staleness state |
| `pty/inject.rs` | Logical clear and exact PTY input injection |
| `pty/job.rs`, `pty/spawn_diagnostics.rs` | Spawn orchestration and diagnostics |
| `pty/output.rs` | PTY output dispatch |
| `pty/context_scrape/` | Context scraper engine |
| `pty/watchers/` | Context-scrape watchers (#1171) |
| `pty/terminal_snapshot/` | Terminal snapshot rendering |
| `telegram/types.rs` | `TelegramBotConfig`, `BridgeInfo`, `BridgeStatus` |
| `telegram/api.rs` | `send_message()`, `get_updates()` |
| `telegram/manager.rs` | `TelegramBridgeManager`, `OutputSenderMap` |
| `telegram/bridge.rs` | vt100 pipeline, `RowTracker`, agent filters, output/poll tasks |
| `telegram/redact.rs` | Secret redaction for bridge output |
| `telegram/claude_watcher.rs`, `codex_watcher.rs` | Per-agent screen watchers |
| `telegram/jsonl_kernel.rs` | JSONL-based watcher kernel |
| `phone/types.rs` | `OutboxMessage`, PTY-input protocol types |
| `phone/mailbox.rs` | Per-session token authorization, action dispatch |
| `phone/messaging.rs` | Message pump and delivery |
| `phone/consumption.rs` | Message consumption tracking |
| `phone/terminal_snapshot.rs` | Snapshot request/response plumbing |
| `config.rs` | `config_dir()`: current `main` override, adjacent-candidate, write-probe, and home-fallback resolution; inspect release tags for shipped behavior |
| `config/settings.rs` | `AppSettings`, `AgentConfig`, load/save JSON |
| `config/co_managed.rs` | Per-room Co-managed `config.json`, `CoManagedState`, `OffReason` (leaf) |
| `config/teams.rs` | Team discovery, FQNs, routing rules |
| `config/projects.rs` | Dual-path project registry |
| `config/ac_root.rs` | Project AC Root discovery |
| `config/root_agent.rs` | Root Agent layout and identity |
| `config/sessions_persistence.rs` | `PersistedSession`, snapshot/restore |
| `config/coding_agent_profiles.rs` | Profile matrix resolution |
| `config/coding_agents_catalog.rs` | Catalog of coding agents |
| `config/config_seed.rs`, `seed_manifest.rs` | Config-folder seeding |
| `config/seed_manifest.rs` | Seed manifest + project gate |
| `config/agent_memory.rs`, `agent_creation.rs` | Agent matrix layout and creation |
| `config/project_settings.rs`, `config/loops.rs` | Project settings, Loop config |
| `config/injected_messages.rs` | Injected PTY message templates |
| `config/activity_log.rs` | Activity log |
| `config/coordinator_clocks.rs` | Orchestrator idle clocks |
| `config/replica_identity.rs` | Replica identity verification |
| `config/session_context.rs` | Session context reading |
| `config/seeded_context_templates.rs` | Context template seeding |
| `config/archive_gate.rs`, `instance_gitignore.rs`, `daemon_pid.rs`, `placeholders.rs`, `profile.rs` | Supporting config |
| `commands/session.rs` | create, destroy, switch, rename, list, selection |
| `commands/pty.rs` | pty_write, pty_resize |
| `commands/config.rs` | get/update_settings, save_debug_logs |
| `commands/telegram.rs` | attach, detach, list_bridges, get_bridge, send_test |
| `commands/window.rs` | detach_terminal, close_detached_terminal |
| `commands/repos.rs` | search_repos |
| `commands/voice.rs` | voice_transcribe (Gemini API) |
| `commands/ac_discovery.rs` | branch/repo discovery |
| `commands/task.rs` | `TASK.md` operations |
| `commands/loops.rs` | Project Loop CRUD |
| `commands/resource_monitor.rs` | resource snapshots + thresholds |
| `commands/screenshot.rs` | window screenshot capture |
| `commands/spec_board.rs` | Spec Board operations |
| `commands/entity_creation.rs`, `agent_creator.rs` | agents/teams/rooms creation |
| `commands/role_templates.rs` | role-template picker |
| `commands/project_settings.rs` | per-project settings |
| `commands/non_stop.rs` | non-stop mode |
| `commands/wg_delete_diagnostic.rs` | room delete diagnostics |
| `commands/co_managed.rs` | `co_managed_get`, `co_managed_set_enabled`, `co_managed_effective_state` |
| `commands/testability.rs` | test-only bridges |
| `cli/` | CLI verbs: send, list-peers, terminal-snapshot, coding-agent, api-client, window-list, window-screenshot, ... |
| `api/` | Control-plane API server: auth, audit, dispatcher, handlers, message store |
| `loops/` | Loop scheduler, delivery, events, non-stop watchdog |
| `resource_monitor/` | Process registry, watchdog, per-window reporting |
| `screenshot/` | Screenshot capture (Windows, macOS, Linux/X11) |
| `voice/` | Voice transcription tracking |
| `web/` | Embedded web server, WebSocket broadcast, embedded auth |
| `capture.rs`, `capture/` | Co-managed capture types and child modules (#2232) |
| `capture/record.rs` | `CapturedRecord`, with `provider_final` and `turn_identified` |
| `capture/key.rs`, `capture/registry.rs` | Consumption keys and per-session owners |
| `capture/sink.rs`, `capture/state.rs` | `CaptureSlot`, epochs and fingerprints, watermark, cut, budget, abstain reasons |
| `capture/armed.rs` | One `AtomicBool` per session, read lock-free at the idle edge |
| `capture/turn_codex.rs` | Codex turn-boundary state machine |
| `capture/catalog.rs` | The user's category catalog and the four destinations |
| `capture/jev.rs` | The single typed Jev call |
| `capture/secrets.rs` | Pre-egress secret detector, runs before any write and any network call |
| `network/` | Network helpers |
| `testability/` | Test-only reset, window info, UI automation verbs |

Not indexed: `tests.rs` and `test_support.rs` contain tests and test construction helpers.

### Frontend (`src/`)

| File | Purpose |
|------|---------|
| `main.tsx` | Entry, window routing by `?window=` param |
| `main/App.tsx` | Main window root: central view routing |
| `main/components/HomeView.tsx` | Home markdown view (fetch, markdown-it, DOMPurify) |
| `main/components/ErrorModal.tsx` | Global error modal |
| `main/components/QuitConfirmModal.tsx` | Quit confirmation |
| `main/stores/centralView.ts`, `main/stores/home.ts`, `main/stores/error-modal.ts` | Main-window state |
| `main/listeners-central-view.ts`, `main/listeners-home.ts` | Main-window event listeners |
| `shared/types.ts` | TypeScript interfaces and the invariant-bearing `SessionSelection` union |
| `shared/session-selection.ts` | Runtime decoder for untrusted selection hydration and events |
| `shared/ipc.ts` | Entry point of the IPC layer: transport selection, decoded selection hydration, the API objects and event listeners |
| `shared/ipc/*.ts` | Factories, one file per area, that build API objects and event listeners for `shared/ipc.ts` over its transport |
| `shared/transport.ts` | Transport abstraction (Tauri vs WebSocket) |
| `shared/transport-tauri.ts`, `shared/transport-ws.ts` | Concrete transports |
| `shared/shortcuts.ts` | Document-level keyboard shortcuts: Ctrl+Shift+W closes the selected session, Ctrl+Shift+R toggles voice capture. Active only while an AC window has focus. |
| `shared/constants.ts` | Window type constants |
| `shared/voice-recorder.ts` | Mic recording → Gemini → PTY inject |
| `shared/console-capture.ts` | Console monkey-patch, 500 entries buffer |
| `shared/stores/settings.ts` | Global `AppSettings` signal |
| `shared/stores/toasts.ts` | Toast host state |
| `shared/stores/resourceMonitor.ts` | Resource monitor state |
| `shared/components/ToastHost.tsx` | Toast host rendering |
| `shared/components/ExternalLinkConfirm.tsx` | External-link confirmation dialog |
| `shared/external-links.ts`, `shared/github-url.ts` | External-link resolution |
| `shared/screenshot-hotkey.ts`, `shared/zoom.ts`, `shared/window-geometry.ts` | Window helpers |
| `sidebar/App.tsx` | Sidebar root: events, shortcuts, bridge subs |
| `sidebar/stores/sessions.ts` | Session rows plus authoritative selection state |
| `sidebar/stores/bridges.ts` | `bridges[]` reactive store |
| `sidebar/stores/project.ts` | Project/room/replica tree |
| `sidebar/components/ProjectPanel.tsx` | Projects, rooms and replicas → `SessionItem` |
| `sidebar/components/RoomGroupRail.tsx` | Room group rail with raise-hand indicators |
| `sidebar/components/SessionItem.tsx` | Status dot, name, git branch, mic, telegram, detach, close |
| `sidebar/components/AcDiscoveryPanel.tsx` | Branch and repo discovery panel |
| `sidebar/components/AgentPickerModal.tsx` | Coding-agent profile assignment modal: assigns a profile to one target, with replica/kind/room scope |
| `sidebar/components/AgentUpdateOverlay.tsx` | Startup coding-agent update overlay and prompt |
| `sidebar/components/CodingAgentQuickConfiguration.tsx` | Inline coding-agent configuration |
| `sidebar/components/ContextBadge.tsx` | Per-session context-usage badge |
| `sidebar/components/ContextTemplateUpdateModal.tsx` | Context-template update flow |
| `sidebar/components/ProfileOutdatedBadge.tsx` | Profile-drift badge |
| `sidebar/components/RaiseHandIcon.tsx` | Raise-hand indicator |
| `sidebar/components/TeamContextAlertsEditor.tsx` | Per-team context-alert thresholds |
| `sidebar/components/WorkgroupGroupsModal.tsx` | Room group administration |
| `sidebar/components/ZoomStepper.tsx` | Sidebar zoom control |
| `sidebar/components/Titlebar.tsx` | Sidebar titlebar: zoom, web-server menu, screenshot chip |
| `sidebar/components/ActionBar.tsx` | Project creation + Settings gear |
| `sidebar/components/SettingsModal.tsx` | Settings tabs: General, Coding Agents, Resources, Watchers, Integrations |
| `sidebar/components/OpenAgentModal.tsx` | Repo search → agent picker → launch |
| `sidebar/components/NewTeamModal.tsx`, `EditTeamModal.tsx`, `NewWorkgroupModal.tsx`, `NewEntityAgentModal.tsx` | Entity creation |
| `sidebar/components/NewLoopModal.tsx`, `EditLoopModal.tsx` | Loop CRUD UI |
| `sidebar/components/ArchivedProjectsModal.tsx`, `AutoUnarchiveModal.tsx` | Archive handling |
| `sidebar/components/RestartPromptModal.tsx`, `OnboardingModal.tsx`, `RootAgentBanner.tsx`, `WebServerMenu.tsx` | App chrome |
| `terminal/App.tsx` | Terminal root: authoritative selection reconciliation and detached mode |
| `terminal/stores/terminal.ts` | Ordered selection state, connection generation, binding state, live-only `activeSessionId` |
| `terminal/components/TerminalView.tsx` | xterm.js multi-session container, WebGL, FitAddon |
| `terminal/components/Titlebar.tsx` | Session name, shell, DETACHED badge |
| `terminal/components/StatusBar.tsx` | Launch command, mic button, clear input, watchers |
| `terminal/components/LastPrompt.tsx` | Last command display per session |
| `terminal/components/WorkgroupTask.tsx` | TASK.md title/status |
| `terminal/components/TaskCleanConfirmModal.tsx` | Task clean confirmation |
| `resource-monitor/` | Resource Monitor window app |
| `watchers/` | Watchers window app |
| `screenshot-overlay/` | Screenshot selection overlay |
| `spec-board/` | Spec Board window app |
| `browser/` | Non-Tauri browser build |
| `context-history/` | Per-agent context history, sessions and timeline UI |

Not indexed: `assets/` contains static image assets.

### Config Files

| File | Purpose |
|------|---------|
| `src-tauri/tauri.conf.json` | Tauri config, app version, window defs, capabilities |
| `src-tauri/Cargo.toml` | Rust dependencies |
| `package.json` | Frontend deps, scripts (`tauri dev`, `kill-dev`) |
| `vite.config.ts` | Vite config, `__APP_VERSION__` injection from tauri.conf.json |

---

Checked against `main` at commit da58de7706497f27502ad158e14bd9290d9b7665 on 2026-11-13.
