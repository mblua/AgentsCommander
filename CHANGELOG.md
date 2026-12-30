# Changelog

All notable user-facing changes are tracked here and in [GitHub Releases](https://github.com/mblua/AgentsCommander/releases).

This file follows a lightweight [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) shape: one section per release in reverse-chronological order. Each entry groups changes under **Added / Changed / Removed / Fixed / Security** where useful.

## Unreleased

## 0.52.0

### Added

- **Mobile web page.** On screens up to 768 px wide, the embedded web server serves a page with three tabs, **Question Board**, **Rooms** and **Updates**, and a separate terminal screen. Its selection never changes the one on the desktop, and a stopped session starts only after you press **Wake**. `?view=mobile` and `?view=desktop` force one layout. (#6219, #6222)
- **Updates view.** Beside **Rooms** in the sidebar, it lists the rooms that stopped and where each one was left, also after a restart. A click on an entry opens the terminal of its orchestrator and reopens the room if it is closed; a right click opens the orchestrator's menu. (#6158, #6159, #6182, #6192)
- **Question board, organized by room.** Questions are grouped by project and room, with the room's task title, a focus mode and a color per project from an editable palette. The board keeps its filters, picked options and typed answers, leaves out archived projects, shows URLs as links, and can hide a room's questions for later. Each project header shows its pending questions; that badge and the orchestrator's badge open the board already filtered. (#5977, #5984, #6000, #6002, #6005, #6006, #6007, #6008, #6029, #6030, #6037, #6039, #6180, #6187, #6227, #6228)
- `agentscommander telegram-transfer` moves a Telegram bot to another awake session, or detaches it, without showing its token. (#6217, #6218)
- Messages sent through the Telegram bridge start with the project, the room or session, and the context usage, for example `MyProject - room-28 - CTX 42%:`. (#6220, #6221)
- A room orchestrator can wake the Root Agent with `send --mode wake`, also when it is stopped or was never started. (#6223, #6225)
- A **Show Room** button in the TASK panel opens the sidebar on the room of that session and highlights it. (#6179, #6185)
- AgentsCommander warns at launch when the generated instructions file is larger than the coding agent can read. `agy` and `antigravity` have a default limit of 24000 bytes; **Settings > Coding Agents** has a **Maximum size (bytes)** field for each agent. (#6205, #6207)
- Published blocking-menu patterns defer injections while Antigravity asks `Do you trust the contents of this project?`. (#6202, #6203)

### Changed

- **Loop schedules are checked by a stricter parser.** Some unusual cron expressions are no longer valid, such as `0, 9 * * *`, `0 9 * MON *` or `0 9 15W5 * *`. A saved Loop with one of them stops running and appears in the **Loops that cannot run** notice with the reason; correct its expression. Some Sunday expressions change meaning without a notice: `SUN-SUN` now means Sundays only, and `7L` or `7#L` now count next to another day. Runs on the nights of a clock change can also differ. Schedules built with the **Schedule** panel keep working. (#6162)
- The room group rail hides by default and appears when the pointer reaches the window edge. Turn off **Auto-hide group rail** in Settings to keep it visible. (#6158, #6159)
- Auto-close skips sessions with a Telegram bot assigned by default. A saved `"coordinatorAutoCloseSkipTelegramAssigned": false` is kept. (#6224, #6226)
- The question board button moved from the sidebar to the right of LAST PROMPT. If the web server is off, a click starts it for the current session, only on a loopback address, and changes no setting. (#6090, #6092, #6109, #6114)
- When the context history is available, its button and the Resource Monitor button are now one menu button. (#6020, #6025)
- On Linux, AgentsCommander turns off auto-update for coding agents managed by pacman and shows one warning, instead of failing at each start. (#6009, #6024)
- The generated agent context lists access limits first, and project and team skills before agent skills. The default orchestrator template no longer includes raise-hand guidance or screenshot folder paths; a template you edited is not touched. (#5991, #5994, #6076, #6078, #6087, #6096)
- Tauri 2.13.1. On Windows with monitors of different scales, a window can reopen on the other monitor or with another size. This version was not tested by hand on Windows or macOS before the release. (#4497, #6166)

### Removed

- The Spec Board no longer previews Mermaid diagrams or opens `.mmd` and `.mermaid` files. It is now a text editor for Markdown files, and a refused Open or Save shows its reason. New snapshots go to `.ac/spec-board`; the old ones in `.ac/mermaids` are kept on disk but no longer read. (#6150, #6163)

### Fixed

- Antigravity agents get their complete instructions: a context over the limit is split into several files that Antigravity loads together. (#6206, #6210)
- The Telegram bridge sends only the assistant's replies for Antigravity sessions, not fragments of the terminal screen. (#6213, #6214)
- An agent no longer stays unreachable until AgentsCommander restarts in two cases where waking it failed, before and after its coding agent started. Waiting for a busy replacement no longer uses CPU in a loop. (#6041, #6061, #6094, #6098, #6153, #6157)
- Waking a stopped agent no longer takes you away from the question board, the Resource Monitor, the context history or Home. (#6181, #6191)
- The embedded web page stays visible beside open menus and toasts, instead of being hidden or covering them. (#6048, #6060, #6139, #6149)
- Canceling the close of the main window no longer detaches its terminal. (#5978, #5987)
- The menu of the room group rail closes by itself 1.5 seconds after the pointer leaves it. (#6021, #6022)

### Security

- Without a valid token, the embedded web server answers every path with an empty `404` that does not identify AgentsCommander. (#6063, #6065)
- SQLite 3.54.1 fixes CVE-2026-119375 (RUSTSEC-2026-0459). (#6142, #6152)
- On Linux, `zbus` 5.19.2 and `zvariant` 5.15.2 fix RUSTSEC-2026-0724, RUSTSEC-2026-0740 and RUSTSEC-2026-0741: another local program could cut the app off from D-Bus, use up its memory or make it panic. (#6204)
- `glib` 0.22.11 fixes RUSTSEC-2024-0429 on Linux, and the unmaintained `chrono` crate is replaced by a small crate of this project. (#4497, #6166, #6164, #6190)

### Notes

- `app.log` records more about how the main window closes or disappears, and about the work that stops the final save at shutdown. (#5978, #5987, #5995, #6001, #6045, #6050)
- Building from source needs Node 26. The npm package still supports Node 18 and later. (#6154, #6156)
- About 170 refactor, test and CI PRs that keep behavior: Rust module cycles reduced to one group of 22 modules, long lines folded in the frontend, and large test files split. Dependency updates in Cargo and npm. (#4483, #6116, #6120, #6138, #6140, #6141, #6145)

## 0.51.0

### Added

- **Question board.** Room agents post questions for you with `agentscommander question post` (the question, a short explanation, more detail, 2 to 8 options, one or several choices, optionally blocking) and then `reply`, `close` or `get` them. The **Questions** window lists every question of the instance with project and room filters, search and optional project sections; each card shows its number and project, and each question keeps its whole thread. Your answer is injected into the asking agent's terminal; if the terminal is blocked (typing hold or blocking menu), the notice waits and is delivered when the block ends, also after a restart. Enter sends an answer and Shift+Enter adds a line; all text in the window can be selected and copied. New projects get a `question-board` skill. (#5886, #5895, #5904, #5906, #5915, #5916, #5941, #5945)
- A question button next to Home in the toolbar shows how many open questions wait for your answer, red when one of them is blocking; it replaces the sidebar **Questions** row. Orchestrator rows show the same count for their room. (#5962, #5964, #5965, #5969)
- `agentscommander coding-agent profile list|add|update|clear|remove` manages Coding Agent profiles without the GUI. (#5794, #5841)
- AgentsCommander adds missing default project skills (`question-board`, `self-handoff`) to existing projects at startup and never overwrites a skill you edited. Settings > General > Agents has one checkbox per skill, on by default; turning one off stops adding or repairing it, and copies already there are kept. (#5914, #5926)
- Settings > General has a **Feature flags** category for 12 switches that before needed a hand-edited settings file: 7 stable ones, on by default, and 5 under **In development, do not use**, off by default. Defaults do not change. (#5923, #5928)
- An orchestrator's menu has **New loop**, which opens New Loop for that room. Its **Schedule** panel builds the cron expression from presets or a frequency, keeps a custom cron that cannot be shown there, and previews the next runs. (#5957, #5961)
- The Claude status line template shows `model · effort | ctx N% | 5h N% | 7d N%` with reset times, and `--` for a missing value. Context tracking reads both the old and the new row; a saved Claude pattern equal to the old default is read with the new one, and nothing saved is rewritten. (#5932, #5934)
- Published blocking-menu patterns defer injections while Claude shows `API Error: The response stopped arriving`. (#5896, #5897)

### Changed

- A project can no longer be registered, created or restored when its folder name matches, ignoring case, the folder name of another active or archived project. The error names that project. Existing duplicates keep working. (#5339, #5356)
- Toasts use the color of their outcome: success green, warning yellow, error red. The new yellow warning toast stays until closed, like errors. The blocked-menu notice and Unleash notices where nothing failed are now warnings. (#5336, #5392, #5742, #5744)
- Response close (`responseCloseIdleSeconds`) defaults to 60 s and accepts 60 to 3600 s. A saved lower value, such as the old default 30, is read as 60. (#5925, #5927)
- The light/dark button sits just left of the screenshot camera and shows the theme it switches to (☀️ in dark mode, 🌙 in light mode). (#5917, #5922, #5924, #5931)

### Fixed

- On Linux, the in-app web browser shows the page inside its panel again, instead of a separate window (0.49.0) or nothing (0.50.0). (#5899, #5909)
- The title bar's Web Server menu is no longer hidden behind an embedded web page. (#5918, #5920)
- In browser mode, the theme button works instead of failing with `Unknown command: set_theme_light`. (#5973, #5974)
- Importing coding agents no longer leaves Settings unsaveable with `sourceProfileConflict`: a profile set is released when no coding agent uses it any more. (#5910, #5913)
- `coding-agent add|update --label` and `coding-agent profile add|update --label` / `--notes` accept values that start with `-`. (#5907, #5908)
- While a Loop delivery waits for a busy orchestrator, the "A due run was coalesced into the pending Loop delivery" toast and its audit row appear once per new due run, not every few seconds. (#5954, #5956)
- The tutorial's last step points at a visible target in every sidebar style. (#5278, #5641)

### Security

- `serde_json` 1.0.157 fixes RUSTSEC-2026-0649 (deserializing `RawValue` from a map skipped JSON validation) and RUSTSEC-2026-0650 (parsing untrusted input could overflow the stack). (#5882, #5883, #5888, #5889)

### Notes

- Documentation: how to make each coding agent show its context usage, quickstart step 3 creates agents and installs templates before the team, warning toasts and the toast eviction rule, and a known testable Root Agent hook error. (#5732, #5735, #5745, #5919)
- Dependency update: the yanked `serde` 1.0.229 moves to 1.0.230. (#5898, #5911)
- About 25 behavior-preserving refactor, test and CI PRs: Rust module dependency cycles broken or reduced (the largest from 280 to 160 modules), thin Tauri command adapters, shared token comparison, typed settings setters, `data-ac-testid` targets for the Questions window, CLI tests that no longer copy the debug binary for each test, and a CI gate for the Tauri alignment checker. (#5017, #5236, #5929, #5939, #5943, #5946, #5947, #5952, #5955, #5959, #5966, #5968, #5971, #5975, #5083, #5153, #4932, #5921)

## 0.50.0

### Added

- Home has a **Tutorials** section. **Build a team: personal assistant, accountant and social media expert** walks you through creating a project, three agents, a team and a room with the real controls. **Build the same team with one message to the Root Agent** gives you one message to copy to the Root Agent, which then creates them; the app never writes into a session. (#5228, #5270, #5287, #5289)
- **Language (Preview)** in Settings > General > Appearance and in the Welcome dialog chooses English or Spanish. The choice applies at once, only to this app or browser, and is kept after a restart. During Preview only the terminal status bar and the Welcome dialog are translated. (#5329, #5337)
- The project menu ("Project: <name>") has **Open Project Folder**, above Archive Project. (#5333, #5334)
- An agent without a session offers **Unleash** in its menu: it opens the Coding Agent screen and starts the agent unleashed. An agent that is already unleashed offers **Leash**, which clears the flag without starting anything. (#5328, #5332)
- On Linux and macOS, SIGTERM, SIGHUP and SIGINT are logged (`[signal] received ...`) and the app shuts down cleanly, so sessions are saved. If shutdown hangs for 60 s, the app exits. (#5275, #5276)
- On Linux, when stderr would go nowhere (desktop launcher or background start), it is kept in `<config-dir>/stderr.log`, with the previous run in `stderr.prev.log`. Attach both to Linux crash reports. (#5279, #5284)
- Published blocking-menu patterns pause Claude's "Quick safety check" and Grok's "Do you trust the contents of this directory?" folder-trust prompts. Installed apps download them. (#5283, #5285)

### Changed

- `close-session` is available to the Root Agent, which can close any room subagent or orchestrator, and to orchestrators, which can close only subagents of their own team and room. Nothing is closed when the target's project name is ambiguous. (#5335, #5345)
- New installs default `roomNumberMask` to `"##"`, so new rooms are named `room-01-<team>`. Saved values and existing rooms are unchanged. (#5338, #5340)
- Two Coding Agents can no longer have the same command and environment variables. Existing duplicates still load and work, and Settings > Coding Agents shows a warning on both rows. (#5288, #5291)
- On Linux and Windows, each instance keeps its WebView data (localStorage, cache, cookies) in `<config-dir>/webview-data/`, so a room test build or another build cannot read or delete the installed app's IPC black-box record. macOS is unchanged. (#5279, #5284)

### Fixed

- In **Context by agent**, the Team, Coding agent, Model at launch and Effort at launch filters keep every option while a filter is active. (#5272, #5277)
- Saving a coding agent whose profiles are identical shows a plain message instead of `DuplicateProfileIdentity`. (#5280, #5290)
- CLI commands no longer panic when writing to stdout fails: a closed pipe exits 0 silently; other errors print `failed printing to stdout: <error>` and exit 1. AutoClose logs a warning and skips a tick instead of panicking when its state is missing. (#5206, #5238, #5248)

### Security

- `dompurify` 3.5.1 fixes GHSA-hrxw-jjj6-2g2j, a bypass of its `SAFE_FOR_TEMPLATES` option. AgentsCommander does not use that option. (#5351, #5352)

### Notes

- Spanish, Brazilian Portuguese and Simplified Chinese READMEs, and a guide recommending Codex Scrollback mode. (#5294, #5301, #5223, #5226)
- Dependency updates: the yanked `pin-project-lite` 0.2.17 moves to 0.2.19, and development tooling clears npm audit advisories (`cross-spawn` 7.1.2, `minimatch` 11.0.10). (#5343, #5346, #5341, #5342)
- About 20 behavior-preserving refactor, test and CI PRs: Sonar findings, cognitive-complexity and long-function splits, sidebar accessibility roles and labels, `data-ac-testid` hooks for New Agent and New Team, logical-clock and child-process tests, and release steps loaded from pinned scripts. (#5172, #5271, #5295, #5296, #3960, #5239, #5174, #5245, #5265, #5266)
## 0.49.0

### Added

- Settings > Coding Agents has **Export** and **Import** buttons. Export saves every coding agent and its A/B/C profiles to `ac-coding-agents-exports_YYYYMMDD_HHMMSS.json`; when the file contains environment variable values, a red sticky warning says so. Import adds the file's agents with new IDs (a duplicated label gets ` (N)`) to the tab draft, kept only when you press Save; an invalid file changes nothing. (#5071, #5129, #5130, #5131)
- On Linux, when sound alerts cannot play because the GStreamer element `autoaudiosink` (gst-plugins-good) is missing, the sidebar sound icon shows a warning badge; pressing it shows the install command for Arch, Debian/Ubuntu and Fedora. (#4843, #4853)
- Settings > General > System > Logging has **Record IPC black box (renderer freeze diagnostics)** (`ipcBlackBoxEnabled`, off by default). A change applies after a restart. (#1707, #5166)
- Hovering the **Preflight command** box lists `%AC_REPLICA_ROOT%`, `%AC_WORKSPACE_ROOT%` and `%AC_MATRIX_ROOT%`, what each resolves to, and that other `%VAR%` markers block launch and `$VAR` is not expanded. (#5139, #5143)

### Changed

- A confirmed screenshot now copies the PNG image to the clipboard. The new setting **Paste image path instead of image** (`screenshotCopyPath`, off by default) keeps the old behavior of copying the file path. The PNG is always saved, and the toast reads `Screenshot saved: <path>`. (#5178, #5199)
- Session warning toasts name the agent and offer **See terminal** when its session is live. (#5146, #5150)
- `engines.node` is `>=22` for development and CI. (#4896, #4897)

### Fixed

- Quitting the app no longer hangs forever on the final session save. (#4929, #4934)
- The team idle clock ignores PTY resize repaints and the first repaint after a restore, so they no longer count as activity. (#2158, #4957)
- In the Open Agent dialog, choosing a repository now opens the agent picker. (#5103, #5213)
- Closing a session can recover a stuck response-close, but only when all close work is proven idle. (#3317, #4854)
- CLI outbox messages are written atomically, so a reader never sees a half-written message. (#5081, #5082)
- Select dropdowns are readable on Linux (WebKitGTK), and the Context History select has enough contrast in the light theme. (#5140, #5200)
- Sidebar, main window and resource monitor controls use native elements and correct roles for screen readers. (#4924, #4962, #5001, #4945, #5183, #5061, #5220)

### Security

- Rust dependency updates for RUSTSEC-2026-0592 (`url` 2.5.9) and RUSTSEC-2026-0594 (`cookie` 0.18.3). (#4863, #4864, #4987, #4988)

### Notes

- About 160 behavior-preserving refactor, test, documentation and CI PRs: issue references removed from code comments and test titles, module docs for every Rust file, reasons for every lint `allow`, `unwrap`/`expect` lints in production code, module-cycle cuts, Sonar findings, less PTY output copying, smaller `tokio` and `reqwest` feature sets, and fewer flaky tests. (#4860, #4868, #4878, #4900, #4949, #4965, #4981, #5181, #5182, #5188, #5198)
## 0.48.0

### Added

- **Temporary Rooms**: a new sidebar category below the Root Agent creates disposable `temp-room-trNN` folders in the app config directory and runs a coding agent there (**Create new Temp Room**). Temporary Rooms are not restored when the app restarts. (#4779, #4782)
- A temp-room agent starts limited to its own folder, receives AgentsCommander CLI credentials, and can message verified room orchestrators and the Root Agent in both directions. `%AC_REPLICA_ROOT%` resolves to the temp room's folder; `%AC_WORKSPACE_ROOT%` and `%AC_MATRIX_ROOT%` fail with a clear error, and the panel warns about them before launch. (#4780, #4809, #4786, #4793)
- Temp-room agents support groups, Non-stop, favorites and **Edit TASK title** / **Clear task title**, like room replicas. Deleting or re-creating a `trNN` folder clears its group membership. (#4805, #4822)
- **Unleash** / **Leash** in the replica menu (above Close Session) and on Temporary Room rows lifts or restores the workspace restrictions of a local replica after a confirmation, and restarts the session fresh. Unleashed rows show a breathing red halo. The Root Agent never shows the item. The flag is removed when its room or replica is deleted. (#4752, #4761, #4762, #4763, #4764, #4765, #4768, #4772, #4826, #4828)
- Coding agents installed through mise are detected and skipped by the startup auto-update, which used to fail on every start. Settings > Auto-update shows "Managed by mise - update with `mise upgrade <command>`". (#4804, #4808)
- Testable Linux builds can save a PNG of the main window with `ui-backend --selector window.snapshot --value <path>`, without moving or focusing the window. (#4248, #4848)
- Sidebar menu controls have unique `data-ac-testid` values, keyed by path, for `ui-*` GUI tests. (#4825, #4829, #4827, #4836, #4841, #4847)

### Changed

- The sidebar has one regex filter. It sits in the group header stuck at the top of the sidebar ("Temporary Rooms" at scroll top, then the stuck project header) and filters temporary rooms and projects. (#4785, #4792, #4810, #4814)
- The **WWW** button is hidden unless `webBrowserEnabled` is `true` in settings.json (off by default). The `web-browser` CLI commands are unchanged. (#4751, #4753)
- The context-history card opens after the mouse stays 2 s on the `CTX %` badge (focus, click and touch still open it at once). All context-history text is now English. (#4796, #4797)
- A raised hand is lowered only by Enter in that session. Scrolling, typing or arrow keys no longer lower it. (#4778, #4781)
- npm 12 and newer skip this package's install script unless allowed. Install docs, the in-app upgrade command and the missing-executable hint now use `--allow-scripts=@mblua/agentscommander`. (#4837, #4840, #4842, #4844)
- Releases bundle `THIRD_PARTY_NOTICES.md` and `LICENSE`, generated from the Rust and npm dependency graphs. (#4491, #4528)
- Semver-compatible npm and Cargo dependency updates. Rust is pinned to 1.98.1 through `rust-toolchain.toml`. (#4769, #4773, #4473, #4530)

### Fixed

- On Linux only one GUI per executable name runs at a time, the same rule as on Windows. (#4788, #4791)
- On Linux, Spec Board accepts spec files inside a repo instead of rejecting them as "outside every valid repo root". (#4604, #4631)
- A render error shows a recovery card with **Try again** and **Reload** instead of a blank window. (#4461, #4479)
- Saving Settings no longer rolls back keys written elsewhere while the modal was open, such as the temp-room agent, sidebar width or window geometry. (#4783, #4789)
- A stuck wake no longer blocks message delivery to an agent forever. It ends with a logged, counted error, and each claimed delivery has a 300 s deadline. (#3263, #4816)
- A poisoned internal lock no longer cascades into panics. (#98, #4730)
- Container cleanup no longer waits 10 s and logs a false timeout when nothing is shutting down. (#4643, #4688)
- The sticky project header is opaque in the deep-space, arctic-ops, obsidian-mesh and neon-circuit sidebar styles. Hovering a sidebar TASK title shows the full title. (#4821, #4830, #4838, #4839)
- Session selection timing is logged off the async worker, and a create ticket is freed before the response, removing two delays and races. (#4813, #4815, #4807, #4812)

### Security

- Each window gets only the Tauri permissions it uses. The screenshot overlay keeps event IPC only. (#4330, #4469)
- External Telegram text, peer messages, handoff prompts and loop prompts pass the PTY text policy before delivery. CR, ESC and other forbidden controls are rejected, never rewritten. (#4309, #4522)
- Debug output redacts bot tokens, session tokens, API keys and other settings secrets. (#4475, #4487, #4637, #4660, #4638, #4745)
- The RTK hooks for Claude Code no longer auto-approve the commands they rewrite; Claude Code's normal permission flow decides. (#4583, #4586)

### Notes

- About 105 behavior-preserving refactor and test PRs. CI adds CodeQL, cargo deny, ESLint, Prettier, an npm audit gate, a PR net-line budget, per-test flaky rates and SHA-pinned actions; TypeScript enables `noImplicitOverride`, `noUnusedLocals` and `noUncheckedIndexedAccess`. (#4315, #4337, #4591, #4633, #4460, #4537, #4596, #4615, #4490, #4738, #4715, #4736, #4527, #4718, #4690, #4700, #4571, #4585, #4587, #4612, #4652, #4671)
- Security threat model, module map, frontend state map and SAFETY notes for every `unsafe` block. (#4493, #4509, #4526, #4532, #4580, #4594, #4653, #4662, #4743)
## 0.47.0

### Added

- Coding Agents and Profiles can run a **Preflight** command before the CLI starts: first the Coding Agent's command, then the effective Profile's. The CLI starts only if every configured command exits with code 0 within its timeout (default 60 s). Container agents with a saved preflight do not launch and show an error. (#3516, #3523)
- **Test preflights** in Settings runs the saved preflight chain for a stopped target without starting the CLI, with live progress and cancel. An empty chain shows "Nothing to test". (#3832, #3909)
- Context heat map: each agent's context usage is recorded locally per project and shown in a "Contexto por agente" view, a coloured sidebar badge and a card. The Root Agent is excluded. (#3532, #3921)
- Settings > **Context Heat Map** (desktop only) turns recording on, sets how many days to keep (1 to 365, default 30) and the session windows used for colours (default 25, 100 and 300 sessions). Recording is off by default, and the sidebar CTX button is hidden until it is on. (#4049, #4078, #4091, #4097)
- Screenshot capture works on Wayland-only Linux sessions (for example Omarchy / Hyprland) through the desktop portal. Settings > Hotkeys > **Add the screenshot shortcut to Hyprland for me** writes AgentsCommander's own key binding into the Hyprland config. (#2774, #4249)
- The titlebar always shows a camera chip. Clicking it takes a screenshot; it shows the key only while the shortcut is active. (#2774, #4249)

### Changed

- The context heat map groups history by session count instead of day, week and month buckets. The old `.ac/heatmap.json` file is ignored, not migrated or deleted. (#4049, #4078, #4091, #4097)
- Windows builds set the static VC runtime explicitly and no longer print the `STATIC_VCRUNTIME is deprecated` warning. Linking is unchanged. (#4047, #4057)

### Fixed

- On Linux the terminal uses a font that really renders monospace, instead of a proportional substitute with wide letter gaps. Windows is unchanged. (#4244, #4247)
- `ui-wait` keeps waiting through app startup instead of failing at once with `automation_not_enabled` or `automation_session_missing`. On timeout it prints the last diagnostic. (#4255, #4287)
- A container global sweep keeps its last real error when later attempts only hit the deadline. (#4151, #4156)

### Security

- The embedded web browser refuses to load the app's own origin, where app commands would bypass the remote access checks. External pages work as before. (#4289, #4322)
- Frontend sources are checked for raw HTML sinks, and branch-name validator logs strip line breaks. (#4300, #4333, #4171, #4173, #4182, #4183)

### Notes

- About 315 behavior-preserving refactor PRs resolve SonarCloud findings (nested ternaries, regex, accessibility labels, duplicated code), split complex functions and move code to single owners. (#4170, #4172, #4297, #4326, #4351, #4411)
- CI runs the frontend regression on every PR, skips npm install scripts in workflow installs, fails on stale complexity allowlist entries and enforces gate 04 on PR trees. Text files use LF through `.gitattributes`. (#4291, #4328, #2076, #2077, #4180, #4181, #4184, #4166, #4167, #4098, #4122, #4243, #4245)
- The testable build can be produced on Linux (`agentscommander_testeable.exe` copy of the Linux binary). (#4248, #4257)
## 0.46.0

### Added

- A **WWW** button next to Home opens an embedded web browser in the central pane, with back, forward, refresh and a URL bar. Agents can drive it with `web-browser navigate|reload|status`. (#3367, #3427)
- Every agent can clear its own live session immediately with `self-clear`, without the idle wait. Pi receives `/new`; a timeout leaves the outcome unknown and is never replayed. Automatic self-clear is unchanged. (#3275, #3279)
- Projects and the Root Agent now receive a default `self-handoff` skill, including existing projects that lack it. User-edited copies are left unchanged. (#3374, #3376)
- `telegram-send-message --text` sends a text message through a configured Telegram bot, without an attachment or an active bridge. (#518, #3104)
- Each Project in the sidebar shows a quiet count of files that differ from its cached `origin/main`, including untracked files. Zero hides the count; unavailable data shows a dash. (#3060, #3066, #3061, #3116)
- Settings > General > Agents > Room activity sets how long a room must stay quiet before it counts as idle: 1 to 3600 seconds, default 15. (#3123, #3127, #3124, #3128, #3125, #3129, #3126, #3130)
- New Team can add agents from other projects. Foreign agents keep their source project, shown as a dimmed `@sourceProject` suffix, and only generic assets are copied into a fresh local Matrix: `Role.md`, the skills tree and `default.*` folders. (#3072, #3082, #3073, #3102, #3142, #3154)
- Message files sent with `--send` are archived under the project's `.ac/message-archive/YYYYMMDD/`, so they survive room deletion. Archive failures warn without stopping the send. (#3081, #3090, #3120, #3121)
- Room creation logs each stage with its elapsed time, so slow room creation can be traced to a stage. (#3262, #3268)

### Changed

- Settings > General > Terminal > Response close (**Close terminal after response**) now takes effect: eligible local members close their terminal after a response and the configured idle time, keep the conversation, and resume when new work arrives. (#2854, #3138, #2855, #3165)
- A room stays active through brief gaps between agents. Room indicators, Non-stop and completion sounds now wait for the idle confirmation delay instead of reporting idle early. (#3086, #3114, #3087, #3115)
- Settings hides container options unless the instance setting `containerOptionsEnabled` is true. Saved container settings are preserved. (#3063, #3077)
- Config seed now prefers Agent Matrix templates over project templates: Matrix profile, then Matrix base, project profile, project base and the catalog default. (#2808, #3143)
- Settings > Coding Agents > Environment no longer shows user/system badges. Variables set by AgentsCommander are marked with a red ring instead. (#3134, #3136)
- SELF-HANDOFF asks only for what is needed to resume: first action, open work, blockers, pending decisions, live state and resume pointers. (#1555, #3369)

### Fixed

- Session snapshots and coordinator clocks are flushed to disk before they replace the previous file, so a host crash no longer leaves them empty. (#3278, #3280)
- The last prompt survives restart, wake and resume, and a late session list no longer overwrites a newer LAST PROMPT. (#3155, #3158, #3156, #3161)
- The first click on a Favorites or group rail button is no longer lost when the rail updates. (#3157, #3160)
- Codex's new `Trust this folder?` prompt is recognized as a blocking menu. (#3095, #3096)
- `send` checks Root Agent message filenames with the receiver's rule before printing `Queued`. `send --help` documents the filename format and that `Queued` does not mean delivered. (#3171, #3285)
- Failed self-handoff operations are reported in the UI and to the agent instead of failing silently. (#3189, #3300)
- `send --command clear` to Codex reports a failed fresh-session start as an error and never replays the clear. (#3371, #3457)
- Restoring a Root session marked as fresh no longer resumes the previous conversation. (#3431, #3452)
- An internal notice is checked again after waiting for the terminal, so a session that exited in the meantime receives nothing. (#3286, #3292)
- Closing a session, purging a room or waiting for Host PTY work no longer stalls unrelated mailbox delivery. (#3271, #3302)
- Mailbox archive files always stay inside `outbox/rejected/` and `outbox/delivered/`. Message ids that are not valid file names on Windows, or are too long, use fallback names instead of causing retry loops or duplicate delivery. (#3351, #3419, #3417, #3423, #3426, #3429)
- A folder or link at a receipt path no longer counts as a settled receipt. (#3475, #3497)

### Security

- Outbox request ids must be canonical UUIDs, Root identity is checked by the physical directory instead of its name, and config repair cannot write before read-only authority is established. (#3318, #3323)

### Notes

- New diagnostics: rail click logging, focus-input PTY debug logs and close-block logs for sessions stuck in Closing. Recovery of stuck sessions is still tracked in #3317. (#3092, #3094, #3093, #3103, #3131, #3133, #3248, #3326)
- Internal preparation for choosing profiles per agents file: profile storage keyed by BASE hash, agent-file source APIs and source references in persisted selections. The UI is still pending. (#2902, #3117, #2905, #3141, #2900, #3144)
- Agent and profile records carry optional `id_hash_debug` metadata that shows the inputs of each identity hash. Existing hashes are unchanged. (#3052, #3089, #3098, #3105, #3099, #3106, #3100, #3108, #3101, #3112)
- About 150 behavior-preserving refactor PRs break module cycles, give disk access and global state a single owner, apply Clippy pedantic fixes and remove dead code. CI adds sanitizing, function-length and Clippy lint-budget gates, and PR regression jobs run faster. (#3170, #3173, #3183, #3185, #3296, #3514, #3519, #3524, #3531)
## 0.45.1

### Added

- Native selection screenshots are saved in the active replica's screenshots/ directory, created when needed. Existing captures and explicit window-screenshot --output destinations are unchanged. (#3070, #3074)

### Fixed

- Codex activity detection recognizes complete Working indicators on physical terminal rows when logical row reconstruction misses them. (#3059, #3065)
- An open replica context menu's halo follows its sidebar card when preceding cards change height. (#3069, #3076)

### Changed

- Profile cells derive informational identity hashes from the final agent command/environment and profile arguments/environment. Stable agent IDs, references, sessions and HOME remain unchanged; client metadata mirroring is still pending. (#3050, #3054, #3051, #3067)
- README and quickstart present reusable agent experience, the desktop view and installation options. Settings documentation explains canonical command fields and legacy fallback. (#3044, #3049, #3022, #3055)

### Notes

- Internal preparation adds a persisted container-options preference, centralized settings constructors and strict Matrix copy/provenance helpers. Container UI hiding, exclusive settings ownership and team-creation use of the copy helpers remain inactive. (#3062, #3064, #2993, #3053, #3071, #3075)
## 0.45.0

### Added

- The error popup offers a checkbox to mute future popups of the same error type until the application closes. Logging, Copy and Dismiss remain available; restarting clears the mute. (#3036, #3037, #3039, #3040)
- Opening a replica context menu highlights the originating sidebar card with a short accent pulse and a steady outline until the menu closes. (#3027, #3038)
- The coordinator CLI can replace or clear a task description with `task-set-body`, preserving the title and task status. (#2931, #2941)
- Settings, General, Terminal shows response-close preferences (enabled, idle seconds 1-3600). Runtime behavior for them is not active yet. (#2850, #2851, #2964, #2965)
- DEBUG logging attributes settings-lock acquisition, timeout and release to their owner and operation. INFO logging is unchanged. (#2985, #2988)
- Coding-agent entries carry a derived `id_hash` execution identity next to their unchanged stable `id`, and configured sessions persist a stable binding identity across restore and restart. (#2973, #2974, #2977, #2981, #2983, #2984, #2987, #2989)

### Changed

- Configuration files now write `baseCommand` and `additionalArguments`; the Settings fields are labeled "Base command" and "Additional arguments". The legacy `command` key is still read. (#3019, #3020, #3021, #3023, #3041, #3043)
- Codex stays Busy while its full "Working (... esc to interrupt)" indicator is visible, even with a frozen counter. (#2879, #3028)
- `project-paths.json` is the only source of project paths; existing settings migrate with a backup. CLI consumers read project state without saving settings. (#2951, #2952, #2953, #2954, #2955, #2959, #2966, #2967, #2969, #2971)
- Generated context tells agents to report delegated work to its assigner, teaches the `list-peers-lean --peer` filter, and on Windows prefers Git Bash directly. Unmodified seeded contexts update; customized ones are preserved. (#2871, #2943, #2990, #2991, #3024, #3026)
- Hovering a task title in the sidebar no longer shows the status overlay; status remains available above the terminal. (#2948, #2949)
- portable-pty is upgraded to 0.9.0; hidden Windows sessions answer the initial cursor query instead of waiting for a terminal to attach. (#3029, #3035)
- README describes current solo and team setups and links the official Discord and YouTube channels. (#3030, #3031)

### Fixed

- Saving agent settings preserves the backend-owned Codex HOME keys. (#2972, #2982)
- PAIR writes revalidate their target before effects and use exclusive staging files. (#2960, #2961)

### Notes

- Internal groundwork for recoverable configuration persistence, selection references and response-close admission landed dormant and does not change current behavior. (#2852, #2853, #2893, #2894, #2895, #2896, #2897, #2947, #2950, #2957, #2958, #2968, #2970, #2986)
- Frontend coverage is measured and published to Codecov. (#2962, #3025, #3032, #3033, #3042)
## 0.44.0

### Added

- Room tasks expose complete snapshots and revision-checked status updates through `task-get` and `task-status-set`, including safe idempotent retries. (#2840, #2841)
- The terminal shows task descriptions and an accessible status tooltip; the sidebar also shows the complete current status. Clean backs up the task and its history together. (#2842, #2843, #2844)
- Session context lists project skills and team skills. Room replicas receive their room team's skills; origin agents receive skills from their same-project teams. Skill bodies remain loaded on demand. (#2872, #2873)
- Antigravity settings offer opt-in suggestions for context and weekly quota patterns, preserving custom patterns until the suggestion is selected. (#2836)

### Changed

- New memory rotations live under `memory-archive/`. Existing root-level archives stay untouched and readable. (#2888, #2889)
- Clean and newly created rooms have an empty task description; existing human and legacy descriptions remain until an explicit Clean. (#2935, #2936, #2937)

### Fixed

- CI alerts wait while typing hold is active; subsequent alerts wait for the preceding delivery to finish. (#2770)
- Windows atomic replacement supports long paths during terminal artifact repair and other path-identity operations. (#2923, #2926)
- Regression fixtures cover task snapshots and Windows reparse rejection without requiring link creation in that specific fixture. The simulated reparse fixture does not verify real symlink or junction integration. (#2932, #2924)

### Notes

- Task UI changes have automated coverage; physical keyboard, wheel, contrast and small-window tooltip checks remain incomplete. (#2842, #2843)
## 0.43.0

### Added

- Project coding-agent catalogs support a project policy layer between instance settings and personal overrides. (#2833, #2834)
- Task storage adds status history and paired Clean backups; CLI and UI integration remain for later phases. (#2839)
- Coding-agent settings can store preflight commands and timeouts; command execution is not activated yet. (#2859)

### Changed

- Root Agent instructions are owned by the editable context file. Exact historical defaults migrate with a backup; customized and empty contexts remain authoritative. (#2832)
- Coding-agent installer actions are disabled by default and require an explicit opt-in. The catalog supplies platform-specific commands, with updated installation guidance. (#2800, #2801)
- Configuration regression checks cover state-key readers and prevent tracked configuration from receiving runtime state keys. (#2823)

### Fixed

- Updated Tauri and tao to remove a Windows keyboard reentrancy deadlock. The reported freeze was not reproduced on the old version, so its cause remains unconfirmed. (#2817)
- Enter on the focused Cancel button in New Room cancels rather than creating a room. The physical Windows keyboard check remains pending. (#2809)
- Terminal timestamps and dimensions appear in the upper-right corner. (#2829)
## 0.42.0

### Added

- New Room has a searchable team picker and an optional task title. A blank title creates a Clean task; an explicit title keeps the USER prefix. (#2788)
- Windows Root agents receive an RTK installation skill. (#2806)

### Changed

- Welcome agent cards group installation controls inside the card and show AC Support levels: Stable, Beta or Experimental. (#2784)
- Agent runtime state moves to Git-ignored config.state.no-git.json on the first write. Decision settings remain in config.json; malformed configuration is rejected rather than silently reset. (#2786, #2807, #2816)

### Fixed

- Co-managed capture survives temporary Jev unavailability and offers retained candidates again when ready. (#2756)
- Claude statusline no longer requires jq. (#2789)
- New Team refuses creation with a pending repository URL. (#2814)
- CI completion notifications corroborate previously observed runs before announcing completion. (#2768)
- Maintenance: increased the held-delivery test budget, added desktop wallpapers, and reorganized RTK and Claude statusline documentation, including the Windows runtime prerequisite. (#2767, #2781, #2790, #2803)
## 0.41.0

### Added

- **The Welcome dialog shows which coding agents are installed and can install the missing ones.** Each agent card has a status chip (`Installed`, `Not installed` or `Not needed`) and a `Tested: High|Medium|Low` chip, and the list shows installed agents first. A missing agent with a known install command shows the command, a Copy button and an Install button; the install runs in the background and the card flips to Installed when it succeeds. If it fails, the card says `Install failed.` and a `Show output` button reveals the command, its output and the exit code. The coding-agent catalog has a new optional `installCommands` field, filled for Claude Code, Codex, Pi and OpenCode. ([#2736](https://github.com/mblua/AgentsCommander/issues/2736), [#2738](https://github.com/mblua/AgentsCommander/issues/2738), [#2739](https://github.com/mblua/AgentsCommander/issues/2739), [#2740](https://github.com/mblua/AgentsCommander/issues/2740), [#2741](https://github.com/mblua/AgentsCommander/issues/2741), [#2742](https://github.com/mblua/AgentsCommander/issues/2742), [#2745](https://github.com/mblua/AgentsCommander/issues/2745))
- **Settings > General is split into categories with a search box.** The categories are Appearance, Terminal, Agents, Network & remote access and System; the search box looks across all of them, and a red dot marks a category that holds an invalid value. The window is wider, and on narrow screens the categories become chips. ([#2704](https://github.com/mblua/AgentsCommander/issues/2704))
- **The weekly quota left is shown beside each coding agent name** in the terminal agent picker and in Settings > Coding Agents, when a valid reading exists. ([#2681](https://github.com/mblua/AgentsCommander/issues/2681))
- **Codex weekly quota is supported.** A quota source can now read a remaining percentage, as Codex shows it (`weekly 87% left`), and new Codex agents get a suggested weekly pattern by default, from the catalog or when added by hand. Codex agents that already stored an older pattern keep it; **Use suggested pattern** updates them. ([#2686](https://github.com/mblua/AgentsCommander/issues/2686), [#2687](https://github.com/mblua/AgentsCommander/issues/2687), [#2688](https://github.com/mblua/AgentsCommander/issues/2688), [#2726](https://github.com/mblua/AgentsCommander/issues/2726))
- **A replica row says when its saved coding agent was not found.** When AC adopts another profile for it, an amber notice under the row reads `Saved coding agent not found. Using <agent>, same <configuration|name|command>.` It can be dismissed and stays dismissed while the app runs. ([#2568](https://github.com/mblua/AgentsCommander/issues/2568))
- **The sidebar can be used from the keyboard.** Project headers, team headers, Loop rows, replica rows, active sessions and discovery rows take a Tab stop and open or toggle with Enter or Space; the buttons inside a row keep their own action. ([#2655](https://github.com/mblua/AgentsCommander/issues/2655), [#2657](https://github.com/mblua/AgentsCommander/issues/2657), [#2658](https://github.com/mblua/AgentsCommander/issues/2658), [#2659](https://github.com/mblua/AgentsCommander/issues/2659))

### Changed

- **Config files have new names, and you cannot downgrade past this version.** On the first start, AC renames its settings, blocking-menus and coding-agent catalog files to the layered names of the [file naming convention](docs/reference/file-naming.md), for example `settings.json` to `settings.30.instance.no-git.json`, and moves coding agents and their profiles into `agents.30.instance.no-git.json`. The migration runs once, records what it did in `naming-migration.state.no-git.json`, and never deletes or overwrites a file: when both names exist, the new file wins and the old one is kept as `<old name>.deprecated-<n>.no-git`. There is no compatibility shim. An older build started after the migration finds no settings file, starts from defaults, and leaves your real settings untouched under names it does not know. ([#2470](https://github.com/mblua/AgentsCommander/issues/2470))
- **Project and Loop files are renamed too.** `.ac/project-settings.json` becomes `.ac/settings.50.personal.no-git.json`, and each Loop's `state.json` becomes `loop.state.no-git.json`, under the same once-only migration. AC adds the matching rows to `.ac/.gitignore` before renaming, and the Settings screens and docs use the new names. ([#2703](https://github.com/mblua/AgentsCommander/issues/2703), [#2713](https://github.com/mblua/AgentsCommander/issues/2713), [#2714](https://github.com/mblua/AgentsCommander/issues/2714), [#2715](https://github.com/mblua/AgentsCommander/issues/2715), [#2716](https://github.com/mblua/AgentsCommander/issues/2716), [#2717](https://github.com/mblua/AgentsCommander/issues/2717), [#2718](https://github.com/mblua/AgentsCommander/issues/2718), [#2719](https://github.com/mblua/AgentsCommander/issues/2719), [#2720](https://github.com/mblua/AgentsCommander/issues/2720))
- **The project website is now agentscommander.org.** The npm package homepage and the docs point to it. ([#2764](https://github.com/mblua/AgentsCommander/issues/2764))

### Fixed

- **Agents start again on Linux.** After 0.40.0, agents launched in a terminal on Linux could fail with `not found in PATH`. Every place that starts an agent or a helper now uses the same search path AC already resolved. Windows is unchanged. ([#2684](https://github.com/mblua/AgentsCommander/issues/2684), [#2685](https://github.com/mblua/AgentsCommander/issues/2685))
- **The light theme is readable.** Toasts, the Save button, pending status, sidebar text and many hard-coded dark-only colours now have light-theme values, and the selected-row rail is dark in light mode unless you picked a colour. ([#2744](https://github.com/mblua/AgentsCommander/issues/2744), [#2746](https://github.com/mblua/AgentsCommander/issues/2746), [#2747](https://github.com/mblua/AgentsCommander/issues/2747), [#2748](https://github.com/mblua/AgentsCommander/issues/2748), [#2749](https://github.com/mblua/AgentsCommander/issues/2749), [#2751](https://github.com/mblua/AgentsCommander/issues/2751))
- **A Loop whose room is missing on this machine can be disabled and stops repeating errors.** It shows one notice instead of a toast on every run, and the dialog offers **Disable loop (all machines)**. Enabling it still needs the room. ([#2733](https://github.com/mblua/AgentsCommander/issues/2733))
- **Loops are safer to edit while they run.** Saving a Loop no longer waits for a delivery in progress, config and state files are written atomically and locked across AC processes and the CLI, and a prompt that was delivered but whose state write failed is not delivered again. ([#2678](https://github.com/mblua/AgentsCommander/issues/2678), [#2682](https://github.com/mblua/AgentsCommander/issues/2682), [#2694](https://github.com/mblua/AgentsCommander/issues/2694), [#2695](https://github.com/mblua/AgentsCommander/issues/2695), [#2698](https://github.com/mblua/AgentsCommander/issues/2698))
- **Wake messages are no longer lost on shells that submit with Enter.** The extra line ending that left the message unsent is removed. ([#2586](https://github.com/mblua/AgentsCommander/issues/2586))
- **A newer co-managed capture is no longer dropped** when it arrives right after a previous one was committed. ([#2756](https://github.com/mblua/AgentsCommander/issues/2756))
## 0.40.0

### Added

- **Coding agents have tips and a Best Practices window.** Each agent card in Settings > Coding agents has a Tips button that shows that agent's tips, and a new **Best Practices** button shows the general tips, with a params placeholder and a docs link per agent. The tips ship with AC and can be refreshed from the project's published file at startup, at most once every 24 hours; a local `agent-help.local.json` can add to them, and if it is invalid both windows say why it was ignored. ([#2136](https://github.com/mblua/AgentsCommander/issues/2136), [#2137](https://github.com/mblua/AgentsCommander/issues/2137), [#2138](https://github.com/mblua/AgentsCommander/issues/2138), [#2139](https://github.com/mblua/AgentsCommander/issues/2139), [#2143](https://github.com/mblua/AgentsCommander/issues/2143), [#2144](https://github.com/mblua/AgentsCommander/issues/2144), [#2145](https://github.com/mblua/AgentsCommander/issues/2145))
- **Agent chips show the weekly (7-day) quota as a fill.** The agent chip on origin sessions and on room replicas is filled red for the used share and green for the rest, read from the coding agent's statusline; Claude Code is supported first. Each coding agent has a new weekly quota pattern field in Settings with a suggested pattern, and the reading is shared per agent, so a replica with no session shows its configured agent's value. ([#2494](https://github.com/mblua/AgentsCommander/issues/2494), [#2495](https://github.com/mblua/AgentsCommander/issues/2495), [#2496](https://github.com/mblua/AgentsCommander/issues/2496), [#2497](https://github.com/mblua/AgentsCommander/issues/2497), [#2498](https://github.com/mblua/AgentsCommander/issues/2498), [#2499](https://github.com/mblua/AgentsCommander/issues/2499), [#2500](https://github.com/mblua/AgentsCommander/issues/2500), [#2501](https://github.com/mblua/AgentsCommander/issues/2501), [#2591](https://github.com/mblua/AgentsCommander/issues/2591), [#2592](https://github.com/mblua/AgentsCommander/issues/2592))
- **Room numbers can be zero-padded with a mask.** The new `roomNumberMask` setting (default `#`, 1 to 9 `#` characters) sets the minimum width of new room numbers; Settings shows a live example and rejects an invalid mask on save. Wider numbers are never cut, existing rooms are not renamed, and with the default the names are the same as before. ([#2509](https://github.com/mblua/AgentsCommander/issues/2509), [#2510](https://github.com/mblua/AgentsCommander/issues/2510), [#2511](https://github.com/mblua/AgentsCommander/issues/2511))
- **`room activity` gained filters and CI details.** New flags `--rooms`, `--team`, `--working true|false`, `--ci-state running|idle|unknown`, `--title-regex` and `--hide-clean` combine with AND; an invalid value or regex exits 1 with a clear error. The JSON output adds `ciRunIds`, `ciPullRequests` and `ciUnknownReason`, and existing fields are unchanged. ([#2473](https://github.com/mblua/AgentsCommander/issues/2473))
- **The Resource Monitor has a column header strip.** Agent, State, Procs, Private, Working set and CPU captions sit above the agent rows and stay visible while scrolling when the pane is at least 860px wide; narrower panes show tooltips on the cells instead. ([#2582](https://github.com/mblua/AgentsCommander/issues/2582))
- **The selection-lock panel explains its counts.** The agent picker names each replica that the protection count skipped and why, and the counter says `counting…`, `not counted yet` or `count failed` instead of bare symbols. ([#2557](https://github.com/mblua/AgentsCommander/issues/2557), [#2556](https://github.com/mblua/AgentsCommander/issues/2556), [#2572](https://github.com/mblua/AgentsCommander/issues/2572))

### Changed

- **Co-managed is now off for the whole app by default, because the feature is in development.** A new global switch, `coManagedEnabled` in `settings.json`, defaults to `false`. While it is off, no room is co-managed, the **Co-managed** checkbox is not drawn and AC makes no Jev calls. Rooms you already enabled become inert when you update; their `.co-managed/config.json` is left untouched, so they come back as they were once you turn the switch on. To turn it on, add `"coManagedEnabled": true` to `settings.json` and restart AC; there is no UI control. ([#2491](https://github.com/mblua/AgentsCommander/issues/2491))
- **Releases are published to the npm `next` dist-tag first.** Every release now goes to `@mblua/agentscommander@next`, and `latest` only moves when a maintainer promotes the tested version by hand. The GitHub Release is not marked latest when published, and the in-app update notice appears only after promotion. The npm README tells testers how to install `@next` and links the `#testers` Discord channel. ([#2029](https://github.com/mblua/AgentsCommander/issues/2029))
- **Coding agents are reordered by drag and drop.** Settings > Coding Agents and the Assign profile agent picker replace the up/down arrows with a grip you drag, plus keyboard pick-up (Space, arrows, Escape; Alt+Up/Down in the picker). Expanding the Coding Agents card with its chevron now also selects the agent rail. ([#2542](https://github.com/mblua/AgentsCommander/issues/2542), [#2543](https://github.com/mblua/AgentsCommander/issues/2543), [#2544](https://github.com/mblua/AgentsCommander/issues/2544), [#2545](https://github.com/mblua/AgentsCommander/issues/2545), [#2577](https://github.com/mblua/AgentsCommander/issues/2577), [#2594](https://github.com/mblua/AgentsCommander/issues/2594))
- **Coding-agent profiles are matched by a portable identity.** The profile hash is now the same for the same configuration on every OS, so after updating, existing sessions show as outdated until relaunched. A session's coding agent is resolved by hash, then label, then command, and a restart whose agent can no longer be resolved fails with `unresolved_coding_agent_reference` and keeps the old session instead of guessing. Session and replica rows show a badge (`B·nombre` or `B·cmd`) when the profile was matched by agent name or by command. ([#2430](https://github.com/mblua/AgentsCommander/issues/2430), [#2431](https://github.com/mblua/AgentsCommander/issues/2431), [#2433](https://github.com/mblua/AgentsCommander/issues/2433), [#2434](https://github.com/mblua/AgentsCommander/issues/2434), [#2450](https://github.com/mblua/AgentsCommander/issues/2450), [#2451](https://github.com/mblua/AgentsCommander/issues/2451), [#2435](https://github.com/mblua/AgentsCommander/issues/2435))
- **The profile params field wraps and grows while you edit it.** It no longer scrolls sideways; it expands to show the full text on focus and collapses on blur. Params stay on one line: Enter is ignored and pasted newlines become spaces. ([#2597](https://github.com/mblua/AgentsCommander/issues/2597))
- **The delivered Loop toast says more.** It reads `Loop "<name>" delivered to room N · next <local time>`, leaving out the room or the next time when it is unknown. ([#2538](https://github.com/mblua/AgentsCommander/issues/2538))
- **Resource Monitor warnings sit above the agent rows and name the agent.** Each warning names the agent, room, CLI, size and limit and links to its row; the warnings no longer paint over the rows. ([#2581](https://github.com/mblua/AgentsCommander/issues/2581))

### Removed

- **The Resource Monitor's network placeholder is gone.** Per-agent socket attribution was never implemented, so the row network pill and the header Network tile are removed, and a healthy snapshot now reports `OK` instead of Unknown in the header and the sidebar badge. ([#2583](https://github.com/mblua/AgentsCommander/issues/2583))

### Fixed

- **Restart errors are in plain words and no longer silent.** When a session's coding agent is no longer in Settings, the restart says so and tells you how to pick another one, instead of showing `unresolved_coding_agent_reference`. Waking a stopped replica and right-click > Restart now show a toast when they fail. ([#2573](https://github.com/mblua/AgentsCommander/issues/2573))
- **Coding agents are found when AC is launched from the desktop on Linux and macOS.** AC now adds the usual user folders and the login shell's PATH when looking up an agent CLI, so updates no longer fail with `exit code 127` and installed CLIs no longer show as "not installed". Windows is unchanged. ([#2589](https://github.com/mblua/AgentsCommander/issues/2589))
- **Detached terminal windows close when the app closes.** They are still restored on restart. ([#2563](https://github.com/mblua/AgentsCommander/issues/2563))
- **Co-managed rooms behave correctly when enabled.** The replica row shows the Co-managed message, the row no longer stays busy after the idle edge, the Claude reader attaches to the new session's own transcript, Room reader demand is re-raised when readiness changes and released when co-managed is globally off, a raise racing a disable no longer leaves a demand behind, and the flow is logged for diagnosis. ([#2452](https://github.com/mblua/AgentsCommander/issues/2452), [#2453](https://github.com/mblua/AgentsCommander/issues/2453), [#2454](https://github.com/mblua/AgentsCommander/issues/2454), [#2455](https://github.com/mblua/AgentsCommander/issues/2455), [#2456](https://github.com/mblua/AgentsCommander/issues/2456), [#2516](https://github.com/mblua/AgentsCommander/issues/2516), [#2525](https://github.com/mblua/AgentsCommander/issues/2525))
- **Agent picker previews no longer wait on each other.** The three selection previews share a read turn instead of queueing one at a time. ([#2485](https://github.com/mblua/AgentsCommander/issues/2485))
- **Sidebar readability fixes.** Rail section headers are brighter and bold, the rail Favorites header is no longer clipped, both rail scrollbars line up and use a thin style, the agent chip is readable in the light theme with a stronger dark palette and a redder quota-used tint, and the root banner `>>` toggle is white in the dark theme while the compact row keeps its height. ([#2467](https://github.com/mblua/AgentsCommander/issues/2467), [#2584](https://github.com/mblua/AgentsCommander/issues/2584), [#2578](https://github.com/mblua/AgentsCommander/issues/2578), [#2512](https://github.com/mblua/AgentsCommander/issues/2512), [#2565](https://github.com/mblua/AgentsCommander/issues/2565), [#2519](https://github.com/mblua/AgentsCommander/issues/2519))
- **Escape closes the restart prompt and the context-files panel**, the same as clicking the backdrop. ([#2660](https://github.com/mblua/AgentsCommander/issues/2660))

### Security

- **Hardening from a SonarCloud security pass.** The remote access token and window type read from the URL are validated, reconnect jitter uses a cryptographic random source, the session-bridge Docker image runs as `nobody`, npm installs in CI and Docker skip install scripts, and workflow permissions are set per job. Valid input behaves as before. ([#2645](https://github.com/mblua/AgentsCommander/issues/2645), [#2646](https://github.com/mblua/AgentsCommander/issues/2646), [#2649](https://github.com/mblua/AgentsCommander/issues/2649), [#2651](https://github.com/mblua/AgentsCommander/issues/2651), [#2653](https://github.com/mblua/AgentsCommander/issues/2653))

## 0.39.0

### Added

- **The sidebar can collapse to a compact rail.** A `>>` control on the groups rail collapses the sidebar to the rail, theme, settings and `<<` controls, and the terminal takes the released space. Selecting any group expands it again and restores the width it had before collapsing. A configurable shortcut toggles it (default `Ctrl+Shift+E`, set in Settings); it works with terminal focus and the matched key never reaches the terminal. ([#2236](https://github.com/mblua/AgentsCommander/issues/2236), [#2283](https://github.com/mblua/AgentsCommander/issues/2283), [#2284](https://github.com/mblua/AgentsCommander/issues/2284), [#2285](https://github.com/mblua/AgentsCommander/issues/2285))
- **Coding agents can be reordered.** Move controls on the Settings rows and the profile-assignment Step 1 cards change the order, and both lists now show the saved order instead of an alphabetical one. A failed move shows an inline error and never applies a guessed order. ([#2314](https://github.com/mblua/AgentsCommander/issues/2314))
- **`room activity --project <PROJECT>` lists every room of a project** with its working state, CI state (`running`, `idle` or `unknown`) and task title. It is read-only. ([#2374](https://github.com/mblua/AgentsCommander/issues/2374))
- **Loop modals say when saving restarts the schedule.** Editing a Loop shows a notice only when the save would move the next run; creating a Loop always says the schedule starts at creation. ([#2288](https://github.com/mblua/AgentsCommander/issues/2288))

### Removed

- **The Guide window (Hints and Tutorial) and its ActionBar button are gone.** Home is unchanged, and existing settings files keep loading. ([#2412](https://github.com/mblua/AgentsCommander/issues/2412))

### Fixed

- **A window maximized on a first run is now remembered.** With no placement saved yet, AC samples the window's rectangle at startup, so launch, maximize and close stores that rectangle with `"maximized"` and the next start comes back maximized. A saved rectangle still wins over the startup sample, and a window that is already maximized, fullscreen or minimized when AC starts still stores no rectangle. ([#2393](https://github.com/mblua/AgentsCommander/issues/2393))
- **The Resource Monitor no longer runs out of memory on a process-tree cycle.** Windows PID reuse could leave a parent-PID cycle that made the tree walk loop until the app aborted; each process is now visited once. ([#2443](https://github.com/mblua/AgentsCommander/issues/2443))
- **Codex turns are closed reliably.** The `turn_complete` closure is accepted as well as `task_complete`, and a late answer for a superseded turn is no longer emitted. ([#2356](https://github.com/mblua/AgentsCommander/issues/2356))
- **Config files publish on deep Windows paths.** Paths longer than `MAX_PATH` no longer fail with os error 3. ([#2378](https://github.com/mblua/AgentsCommander/issues/2378))
- **An auto-closed orchestrator keeps its context.** A CI or other internal wake resumes its previous session, and a failed reopen keeps the close markers so a retry still resumes. ([#2411](https://github.com/mblua/AgentsCommander/issues/2411), [#2413](https://github.com/mblua/AgentsCommander/issues/2413))
- **Process liveness is real on Linux and macOS.** Session and `daemon.pid` checks no longer treat every process as alive. ([#2382](https://github.com/mblua/AgentsCommander/issues/2382), [#2394](https://github.com/mblua/AgentsCommander/issues/2394))
- **The Telegram icon in the sidebar menu renders on Linux and macOS.** It was drawn at 0x0 in WebKit. ([#2399](https://github.com/mblua/AgentsCommander/issues/2399))
- **Typing-hold padlock corrections.** The held count has no `#` prefix, the padlock is open and dimmed while inactive and closed and colored while holding, and a manual close releases itself after twice the `typingHoldSeconds` window. ([#2379](https://github.com/mblua/AgentsCommander/issues/2379))
## 0.38.0

### Added

- **Peer wakes are held while you are typing.** A message injected into a session by another agent now waits instead of landing in the middle of your keystrokes. The hold releases after a quiet window, or immediately when you open the padlock added to the terminal status bar, which also shows how many messages are being held. The window is the new `typingHoldSeconds` setting in Settings > General (default 30 seconds, accepted 1-3600; an invalid draft is rejected, never coerced). Your own input is never blocked. ([#2336](https://github.com/mblua/AgentsCommander/issues/2336), [#2337](https://github.com/mblua/AgentsCommander/issues/2337), [#2335](https://github.com/mblua/AgentsCommander/issues/2335))
- **The Resource Monitor has an integral view**, with validated PID filtering, text search, sorting, several pinned expansions at once, a process summary and hierarchy, explicit feedback when observation is partial, accessible controls and a responsive layout. ([#2245](https://github.com/mblua/AgentsCommander/issues/2245), [#2244](https://github.com/mblua/AgentsCommander/issues/2244))

### Changed

- **Terminal snapshots are now enabled by default.** A fresh install and an existing settings file without the key both start with snapshots on; an explicit `false` is preserved and a malformed value still fails closed. The Settings checkbox copy now reads "Enabled by default." ([#2317](https://github.com/mblua/AgentsCommander/issues/2317), [#2318](https://github.com/mblua/AgentsCommander/issues/2318), [#2319](https://github.com/mblua/AgentsCommander/issues/2319), [#2309](https://github.com/mblua/AgentsCommander/issues/2309))
- **The main window remembers its position, size and maximized state.** The placement pair is persisted through one narrow writer, fullscreen and minimized stay transient, and unmaximizing restores the last usable normal rectangle. ([#2348](https://github.com/mblua/AgentsCommander/issues/2348), [#2349](https://github.com/mblua/AgentsCommander/issues/2349), [#2350](https://github.com/mblua/AgentsCommander/issues/2350), [#2347](https://github.com/mblua/AgentsCommander/issues/2347))

### Fixed

- **CI activity on a repository's default branch no longer rings the chip or notifies the orchestrator.** A resolved default branch reports idle whatever GitHub answers, so it adds no room CI activity and sends no `ci-started` or `ci-finished` notice; an unresolved default branch is unchanged. The chip tooltip no longer claims `no CI activity for this commit`, because an absent CI suffix cannot tell idle from unknown. Rate-limit backoff, failure warnings and branch staleness are untouched. ([#2326](https://github.com/mblua/AgentsCommander/issues/2326), [#2329](https://github.com/mblua/AgentsCommander/issues/2329))
- **A coding agent's context file no longer repeats the `Role.md` YAML frontmatter.** That block is display metadata for the agent listing, not role instructions, so it is stripped once at the single join point that writes every generated `AGENTS.md` and `CLAUDE.md`. The canonical `Role.md` on disk keeps its frontmatter. ([#2364](https://github.com/mblua/AgentsCommander/issues/2364))
- **Deferred menu injections no longer surface as an Application Error.** A recoverable deferral from either mailbox injection path is logged at debug instead; real PTY failures still raise Application Error unchanged. ([#1883](https://github.com/mblua/AgentsCommander/issues/1883))
- **Canonical `room-<n>-<team>/<agent>` identifiers are accepted where only the legacy `wg-` form was.** Terminal-snapshot targets and the api-helper session bridge now share one room-aware validator, with every length, delimiter and character restriction unchanged. ([#2316](https://github.com/mblua/AgentsCommander/issues/2316), [#2361](https://github.com/mblua/AgentsCommander/issues/2361))
- **Internal work with no user-visible change**: the cognitive-complexity CI gate and its baseline, capture pipeline and three-platform merge; groundwork for the compact sidebar (core signal, main and browser hosts, terminal pulse, and the `sidebarCompactHotkey` setting) and for reordering registered coding agents (persisted order and its narrow IPC command); added test coverage; and documentation updates. ([#2234](https://github.com/mblua/AgentsCommander/issues/2234), [#2236](https://github.com/mblua/AgentsCommander/issues/2236), [#2306](https://github.com/mblua/AgentsCommander/issues/2306), [#2289](https://github.com/mblua/AgentsCommander/issues/2289), [#2321](https://github.com/mblua/AgentsCommander/issues/2321), [#2323](https://github.com/mblua/AgentsCommander/issues/2323), [#2246](https://github.com/mblua/AgentsCommander/issues/2246), [#2327](https://github.com/mblua/AgentsCommander/issues/2327))
## 0.37.0

### Fixed

- **`list-peers-lean --snapshot-targets` no longer aborts on a neighbouring directory it cannot verify.** A linked or junctioned room, a stale `__agent_*` replica, or a sibling project directory that fails identity verification is now skipped and counted instead of failing the whole command with `Error: unsafe_path` and exit 1. The counts are reported on stderr as integers only (`snapshot_targets_note skipped_project_children=… skipped_rooms=… skipped_replicas=…`), a `[]` result now says why on stderr, and a genuinely rejected `--root` names the rule that rejected it. Every emitted target still passes the same unchanged identity verification, and stdout JSON is unchanged. ([#2228](https://github.com/mblua/AgentsCommander/issues/2228), [#2223](https://github.com/mblua/AgentsCommander/issues/2223))
- **`terminal-snapshot` now says which argument it rejected and why.** Every CLI-originated rejection adds `field=` (when exactly one argument is at fault, from `token`, `root`, `to`, `format`, `output`, `timeout`) and `reason=` to the `terminal_snapshot_error` line, so the six previously identical `invalid_request` failures are distinguishable. `code=` values, exit codes, stdout and the HTTP API are unchanged, and the new tokens are fixed literals that never carry a path or a token. ([#2227](https://github.com/mblua/AgentsCommander/issues/2227), [#2223](https://github.com/mblua/AgentsCommander/issues/2223))

## 0.36.0

### Added

- **The "Update available" toast has a Copy button** that copies the upgrade command to the clipboard. The toast stays open so the command remains readable, and repeated copies reuse one confirmation toast instead of stacking. ([#2135](https://github.com/mblua/AgentsCommander/issues/2135))

### Fixed

- **The CI ring no longer blanks for minutes under GitHub's secondary rate limit.** The remote sweeper reserves every `gh` call against a 30-calls-per-minute budget, prioritizes repositories with confirmed running CI, and backs off a secondary 403 from 60 s instead of jumping to the 900 s cap. ([#2152](https://github.com/mblua/AgentsCommander/issues/2152))
- **Blind-gap notices no longer fire on healthy polling rounds.** The gap threshold rises to 600 s and the default branch-staleness interval drops to 260 s, so the notice means two consecutive lost checks. Installs that already persist `branchStalenessIntervalSecs: 300` keep that value. ([#2149](https://github.com/mblua/AgentsCommander/issues/2149))
- **CI activity counts only runs on the repository's current branch**, matched by exact name, so a branch sitting on the default branch's tip reports no CI and sends no notice. ([#2126](https://github.com/mblua/AgentsCommander/issues/2126))
- **No branch-stale notice on the default branch itself.** The repo chip still shows the orange bar with its behind-count, and an orchestrator row takes the working wash while its repo chip shows CI running. ([#2131](https://github.com/mblua/AgentsCommander/issues/2131))
- **The CI working tint also reaches the Orchestrators strip**, so one orchestrator can no longer appear tinted in the room tree and untinted in the strip. ([#2151](https://github.com/mblua/AgentsCommander/issues/2151))
- **Short status-line bursts after a long silence no longer keep idle sessions awake.** Output following at least 60 s of silence is held as a pending burst and counts as activity only once it reaches 1024 bytes or lasts 3 s, so auto-close and busy/idle edges ignore a coding agent's periodic update check. The per-agent `idleBurst` settings are overridable in `agents.local.json`. ([#2124](https://github.com/mblua/AgentsCommander/issues/2124))
- **Internal system notices survive case-skewed project paths.** A project path spelled with different letter case than the folder on disk no longer drops context alerts and remote-activity notices; filesystem identity still decides the match. ([#2113](https://github.com/mblua/AgentsCommander/issues/2113))
- **The project `.ac/.gitignore` ignores `seed-manifest.toml`**, migrating the previous un-ignore block while preserving user bytes. ([#2090](https://github.com/mblua/AgentsCommander/issues/2090))
- **Documentation corrections** for the seed manifest, portable readme storage after the configuration-directory change, macOS screenshot support, and the remote-activity settings, chip signals and notices. ([#2112](https://github.com/mblua/AgentsCommander/issues/2112), [#2080](https://github.com/mblua/AgentsCommander/issues/2080), [#2087](https://github.com/mblua/AgentsCommander/issues/2087), [#2085](https://github.com/mblua/AgentsCommander/issues/2085))
- **Frontend static-analysis findings were cleared and two test suites made deterministic**, with no behavior change. ([#2108](https://github.com/mblua/AgentsCommander/issues/2108), [#2011](https://github.com/mblua/AgentsCommander/issues/2011), [#1582](https://github.com/mblua/AgentsCommander/issues/1582))
## 0.35.0

### Added

- **Room repositories show remote CI and branch staleness.** When the GitHub CLI (`gh`) is available, a background sweeper checks whether CI is running on each room repository's exact HEAD and whether its default branch has commits the branch lacks. The repo chip shows a yellow ring while CI runs and an orange left bar when the branch is stale; an unknown state changes nothing, and without `gh` the feature stays inert. ([#2064](https://github.com/mblua/AgentsCommander/issues/2064), [#2082](https://github.com/mblua/AgentsCommander/issues/2082), [#2084](https://github.com/mblua/AgentsCommander/issues/2084))
- **The room orchestrator receives remote-activity notices** when CI starts, when CI finishes and when the branch goes stale, with editable message texts. ([#2083](https://github.com/mblua/AgentsCommander/issues/2083))
- **Screenshot capture works on macOS**, with a Screen Recording permission check at capture time and Retina-aware overlay sizing. Real-Mac acceptance is still pending. ([#2086](https://github.com/mblua/AgentsCommander/issues/2086))
- **A global npm install on Linux creates a desktop menu entry.** `agentscommander.desktop` is written under `$XDG_DATA_HOME/applications` (or `~/.local/share/applications`) with the packaged icon. It is skipped for local installs and with `AGENTSCOMMANDER_NO_SHORTCUT=1`, never fails the install, and must be removed by hand. ([#2066](https://github.com/mblua/AgentsCommander/issues/2066))

### Removed

- **The `portable.txt` marker no longer affects configuration selection.** Unsuffixed executables use `$HOME/.agentscommander`; suffixed executables use their adjacent `.agentscommander_<suffix>` directory and refuse to start when it is not writable. `AGENTSCOMMANDER_CONFIG_DIR` still wins. ([#1932](https://github.com/mblua/AgentsCommander/issues/1932))

### Fixed

- **TASK.md lock acquisition retries transient Windows access-denied and sharing-violation errors** under its existing deadline instead of failing. ([#1579](https://github.com/mblua/AgentsCommander/issues/1579))
- **Container shutdown workers are reclaimed after a shutdown overruns its deadline** instead of leaking. ([#1581](https://github.com/mblua/AgentsCommander/issues/1581))
- **CI runs every cargo invocation with `--locked`**, and several static-analysis findings were cleared without behavior changes. ([#2075](https://github.com/mblua/AgentsCommander/issues/2075), [#2088](https://github.com/mblua/AgentsCommander/issues/2088), [#2095](https://github.com/mblua/AgentsCommander/issues/2095), [#2102](https://github.com/mblua/AgentsCommander/issues/2102), [#2107](https://github.com/mblua/AgentsCommander/issues/2107), [#2109](https://github.com/mblua/AgentsCommander/issues/2109))
- A regression test now guards Delete Profile against deleting a held slot. ([#2061](https://github.com/mblua/AgentsCommander/issues/2061))
## 0.34.0

### Added

- **`settings.json` saves keep a bounded backup history.** Every successful save archives the bytes it replaced into five rotating slots, `settings.backup.1.json` through `settings.backup.5.json`, beside `settings.json` in the same configuration directory. Slot 1 holds the version the most recent save replaced; slot 5 is the oldest kept. ([#2058](https://github.com/mblua/AgentsCommander/issues/2058))
- **A global npm install on Windows creates a per-user Start Menu shortcut.** `AgentsCommander.lnk` targets the installed executable and uses its icon. It is skipped for local installs and when `AGENTSCOMMANDER_NO_SHORTCUT=1` is set, never fails the install, and must be removed by hand because npm runs no uninstall scripts. ([#2053](https://github.com/mblua/AgentsCommander/issues/2053))
- **A global npm install on macOS makes the app reachable from Launchpad and Spotlight** through a `~/Applications/AgentsCommander.app` alias to the extracted bundle. It needs no elevation, is skipped for local installs and with `AGENTSCOMMANDER_NO_SHORTCUT=1`, leaves an unrelated application of the same name untouched, and never fails the install. ([#2065](https://github.com/mblua/AgentsCommander/issues/2065))
- **The project global context template seeds an Answering section.** The previous template is recognized and replaced with a backup on scan, so generated standalone templates stay retirable. ([#2031](https://github.com/mblua/AgentsCommander/issues/2031))

### Changed

- **Left click on an offline Agent Matrix row no longer opens the session launch flow.** It shows a notice explaining that replicas, not the matrix, are what gets launched, and that the matrix folder is available from the row's right-click menu. ([#2046](https://github.com/mblua/AgentsCommander/issues/2046))
- **The sidebar lock chip shows only the lock icon**, without the KEEP label. ([#2030](https://github.com/mblua/AgentsCommander/issues/2030))
- **The Coding Agent profile modal scrolls its Profile and Same Profile columns independently.** ([#2038](https://github.com/mblua/AgentsCommander/issues/2038))
- **Documentation updates**: the configuration-directory guides, the macOS and Linux support tiers, the deprecation of the legacy `codingAgentProfiles` settings, the OCA-008 tombstones for enabled Grok and disabled Muse, and Team wording in the use-case recipes. ([#1936](https://github.com/mblua/AgentsCommander/issues/1936), [#2017](https://github.com/mblua/AgentsCommander/issues/2017), [#2019](https://github.com/mblua/AgentsCommander/issues/2019), [#2009](https://github.com/mblua/AgentsCommander/issues/2009), [#2032](https://github.com/mblua/AgentsCommander/issues/2032))

### Fixed

- **A distinct submission is no longer silently deduplicated** when a critical-admission key outlives the completion the caller observes. ([#1580](https://github.com/mblua/AgentsCommander/issues/1580))
- **Assign-and-lock on a replica no longer fails with `stalePreview`.** ([#2051](https://github.com/mblua/AgentsCommander/issues/2051))
- **Delete Profile no longer removes configured profiles from other coding agents.** ([#2057](https://github.com/mblua/AgentsCommander/issues/2057))
- **The sidebar Ungrouped counter agrees with the Ungrouped panel list.** ([#2036](https://github.com/mblua/AgentsCommander/issues/2036))
- **npm publication no longer fails right after a successful publish** when the registry's `latest` dist-tag lags. ([#2042](https://github.com/mblua/AgentsCommander/issues/2042))
- **Reseed tests are deterministic under concurrent same-binary runs.** ([#2001](https://github.com/mblua/AgentsCommander/issues/2001))
- **CI uploads artifacts with a Node 24 release of `actions/upload-artifact`.** ([#2040](https://github.com/mblua/AgentsCommander/issues/2040))
## 0.33.0

### Added

- **Coding-agent selections for replicas can be locked.** Assignments offer ordinary and assign-and-lock scopes with reviewed conflict decisions, independent lock removal, KEEP badges and an explicit Save default for future replicas. Replica creation preserves existing selections and applies Matrix defaults only when a replica config is first created. Selection ownership is retained through restart completion, and re-applying the same locked pair is an unchanged write. ([#1939](https://github.com/mblua/AgentsCommander/issues/1939), [#1940](https://github.com/mblua/AgentsCommander/issues/1940), [#1941](https://github.com/mblua/AgentsCommander/issues/1941), [#1942](https://github.com/mblua/AgentsCommander/issues/1942), [#1943](https://github.com/mblua/AgentsCommander/issues/1943), [#2010](https://github.com/mblua/AgentsCommander/issues/2010))
- **The managed coding-agent catalog is persisted with local overrides.** User edits in `agents.local.json` win and survive restart; the catalog is seeded on first run even when no project is registered, and legacy, edited, foreign or corrupt files are never rewritten. ([#1968](https://github.com/mblua/AgentsCommander/issues/1968), [#1969](https://github.com/mblua/AgentsCommander/issues/1969), [#2021](https://github.com/mblua/AgentsCommander/issues/2021))
- **Grok Build (`grok`) is available in the coding-agent catalog.** ([#1999](https://github.com/mblua/AgentsCommander/issues/1999))

### Changed

- **The Coding Agent assignment modal has a new layout**: three columns, a selection lock bar, Matrix default and Apply to controls, and profile comparison rows that show the launch line. ([#2014](https://github.com/mblua/AgentsCommander/issues/2014))
- **Suffixed executables refuse to start when their adjacent `.agentscommander_<suffix>` configuration directory is not writable**, before any durable write and without a HOME fallback. Unsuffixed executables keep `HOME/.agentscommander`, and explicit overrides are retained. ([#1935](https://github.com/mblua/AgentsCommander/issues/1935))
- **Muse is disabled in the coding-agent catalog.** ([#1999](https://github.com/mblua/AgentsCommander/issues/1999))
- **The npm package README recommends global installation.** ([#1955](https://github.com/mblua/AgentsCommander/issues/1955))

### Removed

- **The legacy pre-v2 `codingAgentProfiles` settings migration was removed.** It ran on every load and dropped profile labels. ([#2018](https://github.com/mblua/AgentsCommander/issues/2018))

### Fixed

- **The npm launcher starts the app on macOS** by resolving the executable inside the installed `.app` bundle. ([#2016](https://github.com/mblua/AgentsCommander/issues/2016))
- **Profile labels survive restart.** ([#2018](https://github.com/mblua/AgentsCommander/issues/2018))
- **Current Codex final answers are forwarded to Telegram.** ([#1997](https://github.com/mblua/AgentsCommander/issues/1997))
- **Injected messages are submitted in Hermes, OpenCode and Grok.** ([#1999](https://github.com/mblua/AgentsCommander/issues/1999))
- **npm release verification installs the Linux runtime before running the CLI.** ([#1988](https://github.com/mblua/AgentsCommander/issues/1988))
- Several intermittent test fixtures are now deterministic. ([#1466](https://github.com/mblua/AgentsCommander/issues/1466), [#1984](https://github.com/mblua/AgentsCommander/issues/1984), [#1996](https://github.com/mblua/AgentsCommander/issues/1996), [#1998](https://github.com/mblua/AgentsCommander/issues/1998))
## 0.32.0

### Added

- **Linux/X11 screenshot capture is available**, with documented capture commands and native build dependencies. ([#1915](https://github.com/mblua/AgentsCommander/issues/1915), [#1916](https://github.com/mblua/AgentsCommander/issues/1916))
- **Muse sessions can resume the latest workspace session automatically** on supported local macOS/Linux launches. Explicit fresh starts and configured arguments retain their own behavior. ([#1873](https://github.com/mblua/AgentsCommander/issues/1873))
- **Blocking-menu patterns now have shipped, local and remote files.** Existing settings arrays are exported once into the local overlay without overwriting operator entries. An enabled-by-default Settings checkbox controls the background startup download, throttled to once per 24 hours. Downloaded files are validated before replacing the cache; failures retain the prior copy, and new patterns apply on the next start. Local overrides take precedence. ([#1905](https://github.com/mblua/AgentsCommander/issues/1905), [#1925](https://github.com/mblua/AgentsCommander/issues/1925))
- **Coding-agent catalog availability and diagnostics are visible in Settings and Quick Configuration**, with a Reload catalog action and guards against stale selections when the primary project changes. Catalog consumers and the startup updater use persisted catalog data without a bundled fallback. ([#1963](https://github.com/mblua/AgentsCommander/issues/1963), [#1964](https://github.com/mblua/AgentsCommander/issues/1964), [#1965](https://github.com/mblua/AgentsCommander/issues/1965), [#1966](https://github.com/mblua/AgentsCommander/issues/1966), [#1967](https://github.com/mblua/AgentsCommander/issues/1967))

### Changed

- **Normal executables now store configuration in the user's home directory, under `.agentscommander`.** An explicit `AGENTSCOMMANDER_CONFIG_DIR` still wins. Unsuffixed executables no longer select an adjacent portable directory, and no old configuration is discovered, copied or migrated automatically. Preserve the active configuration before updating and select its location explicitly when needed. Suffixed instances retain their existing location rules. ([#1868](https://github.com/mblua/AgentsCommander/issues/1868))
- **The Root Agent banner uses its right-click menu for actions**, removing the five hover buttons while retaining the Telegram indicator. ([#1896](https://github.com/mblua/AgentsCommander/issues/1896))
- **Documentation now covers native Linux package installation, platform-specific shell guidance, the Orchestrator alias, and outbound network calls.** The obsolete codebase-memory cache-directory recommendation was removed. ([#1840](https://github.com/mblua/AgentsCommander/issues/1840), [#1951](https://github.com/mblua/AgentsCommander/issues/1951), [#1900](https://github.com/mblua/AgentsCommander/issues/1900), [#1924](https://github.com/mblua/AgentsCommander/issues/1924), [#1897](https://github.com/mblua/AgentsCommander/issues/1897))
- **The Cargo package is named `agentscommander`.** Native regression CI separates focused release builds from test execution, aligns cache targets, and checks the served-path inventory. ([#1934](https://github.com/mblua/AgentsCommander/issues/1934), [#1929](https://github.com/mblua/AgentsCommander/issues/1929), [#1974](https://github.com/mblua/AgentsCommander/issues/1974), [#1946](https://github.com/mblua/AgentsCommander/issues/1946))

### Fixed

- **Concurrent local configuration writes are serialized across processes** to protect persisted settings. ([#1938](https://github.com/mblua/AgentsCommander/issues/1938))
- **Integration tests isolate unsuffixed binaries from the user's configuration.** The built-in coding-agent support table consistently controls catalog filtering and seeding. ([#1867](https://github.com/mblua/AgentsCommander/issues/1867), [#1912](https://github.com/mblua/AgentsCommander/issues/1912))

### Security

- Updated the container base images to Node `22.23.2-trixie-slim` and Debian `13.6-slim`. ([#1931](https://github.com/mblua/AgentsCommander/pull/1931), [#1933](https://github.com/mblua/AgentsCommander/pull/1933))
## 0.31.0

### Added

- **Agents resume automatically after an app restart.** Settings > General gains an **On app restart** section with two checkboxes and two editable restart prompts. When enabled, AgentsCommander restores the saved sessions, wakes the replicas that were working when the app closed, waits until each one is ready for input, and types the configured prompt into it once, so a team picks up where it left off without anyone retyping into every terminal. The existing `Orchestrator wake state` control moves into that section. ([#1793](https://github.com/mblua/AgentsCommander/issues/1793), [#1801](https://github.com/mblua/AgentsCommander/issues/1801), [#1802](https://github.com/mblua/AgentsCommander/issues/1802), [#1803](https://github.com/mblua/AgentsCommander/issues/1803), [#1804](https://github.com/mblua/AgentsCommander/issues/1804))
- **The bar that marks the selected sidebar row now has user-settable width and colour.** Two new fields in Settings set the rail width (up to 14px) and its colour; both are persisted, published to the DOM and validated in the modal. The factory colour is now `#630707`. ([#1796](https://github.com/mblua/AgentsCommander/issues/1796), [#1828](https://github.com/mblua/AgentsCommander/issues/1828), [#1829](https://github.com/mblua/AgentsCommander/issues/1829), [#1830](https://github.com/mblua/AgentsCommander/issues/1830), [#1831](https://github.com/mblua/AgentsCommander/issues/1831), [#1844](https://github.com/mblua/AgentsCommander/issues/1844))
- **Muse Code joins the embedded coding-agent catalog** as a beta preset: command `muse`, macOS and Linux hosts only, no config seed and no update commands. ([#1860](https://github.com/mblua/AgentsCommander/issues/1860))
- **`agentscommander --version` (and `-V`) prints the CLI version.** The npm clean-install check in the release pipeline relies on it, and that pipeline's post-publish verification now tolerates registry propagation delays and compares the provenance registry URL canonically. ([#1826](https://github.com/mblua/AgentsCommander/issues/1826))
- **The Golden Rule block seeded to every room replica now lists six shared filesystem locations:** the project-level `plans`, `tools`, `errors` and `project-shared` directories under the project `.ac` root (read and write), plus the room's `TASK.md` (read-only) and `room-shared/` (read and write). AgentsCommander creates the directories; an already-materialized context picks them up with no migration. ([#1795](https://github.com/mblua/AgentsCommander/issues/1795))
- **New documentation page for running Claude Code with the third-party `codebase-memory-mcp` server**, directly or through an AgentsCommander profile cell. The earlier "why not MCP" stance is removed from the README and the FAQ. ([#1882](https://github.com/mblua/AgentsCommander/issues/1882))

### Changed

- **The Root Agent's right-click menu reaches parity with the replica rows.** Every session-row context menu is now rendered by one catalogue component, so the same items, separators and dismissal behaviour apply everywhere. ([#1871](https://github.com/mblua/AgentsCommander/issues/1871))

### Fixed

- **Blocked-menu notices no longer get lost.** Each session's communication state is reconciled from the 5-second listing poll, so a raised hand and a blocked menu no longer overwrite each other and a dropped event, a reconnect or a window reload heals within seconds ([#1856](https://github.com/mblua/AgentsCommander/issues/1856)); blocked menus surface as one pinned, aggregated toast carrying the latest notice text and requesting taskbar attention ([#1857](https://github.com/mblua/AgentsCommander/issues/1857)); the blocked-menu chip has its own glyph and colour, distinct from a raised hand, and the toast action button is styled ([#1858](https://github.com/mblua/AgentsCommander/issues/1858)); and collapsed projects, teams and orchestrator groups, as well as the sidebar filter, roll the blocked state up so it stays visible ([#1859](https://github.com/mblua/AgentsCommander/issues/1859)).
- **`test-reset --confirm-testeable` now names the process holding the single-instance mutex** (PID, image name, path and handle) instead of only reporting `testable_gui_active`, and the panic paths that leaked a testable process are closed. Windows only. ([#1773](https://github.com/mblua/AgentsCommander/issues/1773))
- **`npm test` can no longer exit non-zero while every test passes.** A debounced settings-preview call fired against an incomplete mock after the test finished. ([#1797](https://github.com/mblua/AgentsCommander/issues/1797))
## 0.30.5

### Changed

- **Releases publish to npm again: the release pipeline was repaired and hardened end to end during its first full execution.** The guard no longer probes a repository setting its workflow token can never read ([#1811](https://github.com/mblua/AgentsCommander/issues/1811)), every build step now runs on the macOS runners' bash 3.2 ([#1813](https://github.com/mblua/AgentsCommander/issues/1813)), the windows runner's own `NPM_CONFIG_PREFIX` no longer aborts the npm-registry guard and bundle assets are matched by their GitHub-sanitized upload names with explicit fail-closed errors ([#1815](https://github.com/mblua/AgentsCommander/issues/1815)), the single bundler updater archive satisfies every ledger `.app.tar.gz` alias and the draft coordinator absorbs the releases-list read-after-write race ([#1817](https://github.com/mblua/AgentsCommander/issues/1817)), and a fresh run purges stale draft assets before its byte-exact uploads ([#1819](https://github.com/mblua/AgentsCommander/issues/1819)). Version 0.30.4 exists only as a GitHub Release: its npm publication was blocked by a toolchain-contract mismatch in release verification, so this version supersedes it on npm and the registry goes 0.30.3 → 0.30.5.

### Fixed

- **A session no longer keeps the amber pending-review dot forever while the backend considers it active.** The sidebar's waiting mirror is reconciled from the backend session list on every poll, so a latched `pendingReview` state the backend no longer reports now clears instead of surviving polling and application restarts. ([#1779](https://github.com/mblua/AgentsCommander/issues/1779))

## 0.30.4

### Added

- **New `self-handoff-and-restart` CLI subcommand.** An agent can hand off through `SELF-HANDOFF.md` and come back on a genuinely new process running the **same configured coding agent** with the **same profile letter**, instead of an in-process `/clear` or a borrowed `self-handoff-and-switch`. Available to Room replicas, origin Agent Matrix agents, and the Root Agent; it does not change the replica's Selection-UI coding-agent or profile assignment, and adds no message-format field. ([#1632](https://github.com/mblua/AgentsCommander/issues/1632))

### Changed

- **Workgroups are now Rooms.** AgentsCommander creates `room-<N>-<team>` directories instead of `wg-<N>-<team>`, and every surface a person or an agent reads calls the concept a Room. **Nothing on disk is renamed, moved, converted or deleted:** every existing `wg-*` directory is still discovered, listed, addressed, operated and deleted exactly as before, and its inter-agent message filenames keep their `wg<N>` short token. Room and legacy Workgroup slot numbers are independent, so a project that already holds `wg-1-<team>` gets `room-1-<team>` next. The CLI gains the canonical names `room`, `purge-room` and `--room`; `workgroup`, `purge-wg`, `--wg` and `--workgroup` remain accepted as deprecated aliases that parse to the identical value and produce identical side effects, exit codes and output, and a later release will remove them. Persisted config keys, event names, IPC command names, refresh reason codes, the outbox `action` value and the `%WORKGROUP%` injected-message token are unchanged, so nothing in flight breaks. ([#1614](https://github.com/mblua/AgentsCommander/issues/1614))
- **Startup coding-agent updates are cancellable, and the update overlay is all English.** Every unfinished row of the startup update timeline carries its own `Cancel` control, and a `Cancel all` control stops the whole pass; a row that is still `Verifying...` counts as unfinished and keeps both. Cancelling stops the step that is running, terminates its process tree, waits for those processes to be gone and prevents the steps after it; it leaves rows that already finished exactly as they are, and it does not reverse an updater command that had already completed. The prompt, the timeline and the cancel controls now share the card, so you can cancel an update while a first-time question is still open: Enter on a focused cancel control cancels without answering, while every other Enter and every Escape still answers `No`. Finished rows now state what actually happened instead of only success or failure: `Ready - <old> -> <new>`, `<version> (Nothing to update)`, `Update completed - Version could not be verified`, `Failed - <reason>` or `Cancelled`, and a cancelled row counts as completed rather than failed and raises no failure notification. The Settings > Coding Agents **Status** column is unchanged: it still reports `Updating...`, `Updated`, `Update failed`, or `-` when this AC start recorded no result for that command. ([#1672](https://github.com/mblua/AgentsCommander/issues/1672))
## 0.30.3

### Changed

- **Releases now publish to npm via OIDC Trusted Publishing.** `publish-npm` pins npm to 11.6.2, because OIDC trusted publishing requires npm >= 11.5.1 and the Node 22 runner ships 10.9.8. The `NPM_AGENTSCOMMANDER` token is retained as a fallback for this release only; npm prefers OIDC and falls back to a token, so the migration carries no risk to the release itself. No application change: this version is functionally identical to 0.30.2. ([#1563](https://github.com/mblua/AgentsCommander/issues/1563))

## 0.30.2

### Added

- **Web server: the bind address is now editable from the titlebar popover.** The PORT row grew into a BIND section (ADDR + PORT). The address chooser offers `Localhost only (127.0.0.1)`, `All interfaces (0.0.0.0)` (which discloses that any device on your network can reach the server), every detected IPv4 with its adapter name (virtual and tunnel adapters grouped and collapsed), and a validated manual entry. A stored address that is no longer on the machine stays visible as a disabled `Unavailable` row. Applying an address restarts a running server, starts a stopped-but-enabled one, and only saves otherwise. ([#1453](https://github.com/mblua/AgentsCommander/issues/1453))

### Changed

- **The context-alert message injected into a coordinator's terminal is now operator-editable**, and its visible prefix changes from `[AgentsCommander context alert]` to `[AC context alert]`. The wording lives in `injected-messages.toml`, next to the executable in the config directory, alongside a read-only `injected-messages.default.toml` reference. Markdown is preserved byte for byte, the placeholders are `%MEMBER%`, `%WORKGROUP%`, `%THRESHOLDS%` and the optional `%OBSERVED%`, and an entry you have edited is never overwritten by an upgrade. `injected-messages reseed --id <id>` (or `--all`) restores a shipped default, taking a timestamped backup first. ([#1157](https://github.com/mblua/AgentsCommander/issues/1157))

### Fixed

- **`close-session` no longer reports a false timeout on graceful closes.** The CLI's delivery-confirmation wait was hardcoded to 30s while a graceful close takes ~30s per session, so 97.9% of graceful closes exited 1 as "delivery confirmation timeout" despite succeeding moments later. The CLI now runs a single wait for the daemon's response (still fast-failing on rejection), budgets `--timeout` + 60 seconds (default 90s, matching `send --confirm-timeout`), and when the wait expires it exits 2 ("outcome unknown": the close keeps running server-side) instead of a fabricated exit 1. Timeout messages now print both UUIDs with correct labels (`request` vs `message`). ([#1440](https://github.com/mblua/AgentsCommander/issues/1440))
- **Web server bind failures are no longer invisible.** The status payload now carries the failed address, port and verbatim OS error; the popover explains the failure in plain language (`Stopped · bind failed`, amber dot) instead of a bare `Stopped`. ([#1453](https://github.com/mblua/AgentsCommander/issues/1453))
- **The titlebar web server toggle now follows runtime state.** A failed bind no longer shows a contradictory `Stop Server`, and starting the server only persists the "enable web server" setting once the server has actually started, so a failed attempt no longer turns it on for every future launch. The `Enable web server` checkbox in Settings remains the way to change that setting directly. ([#1453](https://github.com/mblua/AgentsCommander/issues/1453))
- **Settings no longer reports a web server that failed to start as `Running`.** The Start button in Settings now reflects the actual result of the start attempt. ([#1453](https://github.com/mblua/AgentsCommander/issues/1453))

## 0.30.1

### Changed

- Advanced all desktop, Cargo, root/npm wrapper, lockfile, Tauri, and installer Release references to 0.30.1.
- Routed v0.30.1 through the repository's enabled immutable-Release path.
- Prepared `@mblua/agentscommander@0.30.1` for a separate protected OIDC publication after immutable Release verification.

## 0.30.0

### Added

- Activated v1 seed-manifest emission for project, team, and workgroup flows ([#1109](https://github.com/mblua/AgentsCommander/pull/1109)).
- Added per-agent activity intervals and application lifecycle records in `activity.jsonl` ([#1152](https://github.com/mblua/AgentsCommander/pull/1152)).
- Seeded a per-instance `.gitignore` for generated instance files ([#1165](https://github.com/mblua/AgentsCommander/pull/1165)).
- Added configurable regex watchers over PTY output with an activity window ([#1174](https://github.com/mblua/AgentsCommander/pull/1174)).
- Added rotation of an origin Agent Matrix `memory/` directory when a fresh session spawns ([#1181](https://github.com/mblua/AgentsCommander/pull/1181)).
- Added a user-editable registry for PTY-injected message templates ([#1203](https://github.com/mblua/AgentsCommander/pull/1203)).
- Added a cross-platform checker for `SKILL.md` structure ([#1222](https://github.com/mblua/AgentsCommander/pull/1222)).
- Added authorized terminal snapshots in JSON and PNG through the API and CLI ([#1238](https://github.com/mblua/AgentsCommander/pull/1238)).
- Made the Non-stop pseudo-group favoritable from the groups rail ([#1260](https://github.com/mblua/AgentsCommander/pull/1260)).
- Displayed the active screenshot shortcut in the sidebar ([#1275](https://github.com/mblua/AgentsCommander/pull/1275)).
- Added a setting to disable `activity.jsonl` generation, with generation off by default ([#1300](https://github.com/mblua/AgentsCommander/pull/1300)).
- Added a warning when Default Shell is not configured as a complete executable path ([#1314](https://github.com/mblua/AgentsCommander/pull/1314)).
- Added an authenticated API endpoint for native-window screenshots ([#1316](https://github.com/mblua/AgentsCommander/pull/1316)).
- Added ordered per-agent update commands and the startup auto-update flow ([#1324](https://github.com/mblua/AgentsCommander/pull/1324), [#1326](https://github.com/mblua/AgentsCommander/pull/1326), [#1328](https://github.com/mblua/AgentsCommander/pull/1328)).
- Added `window-list` and `window-screenshot` CLI verbs for native window capture ([#1333](https://github.com/mblua/AgentsCommander/pull/1333)).
- Added a per-agent auto-update dropdown to Coding Agent profiles ([#1345](https://github.com/mblua/AgentsCommander/pull/1345)).
- Added a dedicated collapsible Coordinator Quick-Access section ([#1354](https://github.com/mblua/AgentsCommander/pull/1354)).
- Added shell-specific RTK hooks, including PowerShell tool coverage ([#1426](https://github.com/mblua/AgentsCommander/pull/1426)).
- Added a statusline branch to Claude context suggestions ([#1435](https://github.com/mblua/AgentsCommander/pull/1435)).
- Added native-tool usage records to the RTK savings database ([#1465](https://github.com/mblua/AgentsCommander/pull/1465)).
- Added an artifact registry as the source for per-instance `.gitignore` generation ([#1470](https://github.com/mblua/AgentsCommander/pull/1470)).
- Exposed the web server bind address and startup failures in the UI ([#1475](https://github.com/mblua/AgentsCommander/pull/1475)).

### Changed

- Unified coding-agent badge styling across sidebar rows ([#1168](https://github.com/mblua/AgentsCommander/pull/1168)).
- Removed the unused phone feature and unreachable `sync_workgroup_repos` command ([#1201](https://github.com/mblua/AgentsCommander/pull/1201)).
- Renamed watcher toolbar controls to match the product vocabulary ([#1207](https://github.com/mblua/AgentsCommander/pull/1207)).
- Moved the activity log checkbox below the Log level hint in settings ([#1308](https://github.com/mblua/AgentsCommander/pull/1308)).
- Bounded terminal output admission to prevent renderer saturation ([#1312](https://github.com/mblua/AgentsCommander/pull/1312)).
- Moved the coding-agent catalog into project `.ac` data and recorded per-agent auto-update metadata ([#1322](https://github.com/mblua/AgentsCommander/pull/1322)).
- Added the `{{AGENT_REPOS}}` and `# Agent Repos` context vocabulary while retaining the frozen alias ([#1430](https://github.com/mblua/AgentsCommander/pull/1430)).

### Fixed

- Made Coding Agents row clicks honor 1-rail mode ([#1099](https://github.com/mblua/AgentsCommander/pull/1099)).
- Prevented phantom resource-monitor cap exhaustion on non-Windows platforms ([#1145](https://github.com/mblua/AgentsCommander/pull/1145)).
- Gated the file-in-use classifier by platform ([#1150](https://github.com/mblua/AgentsCommander/pull/1150)).
- Recovered orphaned quarantined Windows resource groups ([#1159](https://github.com/mblua/AgentsCommander/pull/1159)).
- Kept the watcher activity polling chain running after refreshes ([#1212](https://github.com/mblua/AgentsCommander/pull/1212)).
- Bounded the watcher mount chain and armed polling unconditionally ([#1226](https://github.com/mblua/AgentsCommander/pull/1226)).
- Accepted the coordinator entry in `team_members` instead of rejecting the team configuration ([#1247](https://github.com/mblua/AgentsCommander/pull/1247)).
- Excluded Alert me sessions from the Ungrouped sidebar group ([#1278](https://github.com/mblua/AgentsCommander/pull/1278)).
- Matched the Codex profile to the context-first Coding Agent row layout ([#1288](https://github.com/mblua/AgentsCommander/pull/1288)).
- Stopped the orphan-session warning loop in session persistence ([#1296](https://github.com/mblua/AgentsCommander/pull/1296)).
- Moved Git status polling off the async runtime and deduplicated requests ([#1303](https://github.com/mblua/AgentsCommander/pull/1303)).
- Launched Windows agent commands through the configured Default Shell ([#1311](https://github.com/mblua/AgentsCommander/pull/1311)).
- Limited automatic updates to registered coding agents ([#1336](https://github.com/mblua/AgentsCommander/pull/1336)).
- Moved startup restore work off the main thread so the auto-update prompt can render ([#1344](https://github.com/mblua/AgentsCommander/pull/1344)).
- Replayed bounded PTY output history when terminal views are rebuilt ([#1376](https://github.com/mblua/AgentsCommander/pull/1376)).
- Required rendered content before a cold-spawn wake is considered settled ([#1390](https://github.com/mblua/AgentsCommander/pull/1390)).
- Registered the screenshot global hotkey at the start of setup to avoid the startup race ([#1402](https://github.com/mblua/AgentsCommander/pull/1402)).
- Retained diagnostics when saving settings fails ([#1400](https://github.com/mblua/AgentsCommander/pull/1400)).
- Restored PTY broadcast push delivery ([#1432](https://github.com/mblua/AgentsCommander/pull/1432)).
- Made `close-session` wait once for the daemon response ([#1447](https://github.com/mblua/AgentsCommander/pull/1447)).
- Reconciled the screen-parser grid at attach and healed the embedded viewport ([#1450](https://github.com/mblua/AgentsCommander/pull/1450)).
- Made kill verification corpse-aware so terminated processes reach the Terminated state ([#1449](https://github.com/mblua/AgentsCommander/pull/1449)).
- Guaranteed that the PTY attach seed starts on a line boundary ([#1464](https://github.com/mblua/AgentsCommander/pull/1464)).
- Ignored RTK runtime artifacts under Agent Matrix directories ([#1473](https://github.com/mblua/AgentsCommander/pull/1473)).
- Sequenced local TASK writes against session snapshots by owning workgroup ([#1477](https://github.com/mblua/AgentsCommander/pull/1477)).
- Used loopback URLs when opening a browser for wildcard web-server binds ([#1485](https://github.com/mblua/AgentsCommander/pull/1485)).
- Logged a warning when seed rendering panics during terminal-output activation ([#1460](https://github.com/mblua/AgentsCommander/pull/1460)).
- Stopped replica config seeding from persisting `replica_config_file` rows in `seed-manifest.toml`, while retaining support for reading and later pruning legacy rows ([#1487](https://github.com/mblua/AgentsCommander/pull/1487)).

### Security

- Warned in settings that API keys and bot tokens are stored in plaintext ([#1353](https://github.com/mblua/AgentsCommander/pull/1353)).

## 0.20.0 – 2026-07-23

Large release covering everything merged since `0.10.0` (616 commits across ~110 PRs). Headlines: **containerized coding agents** (Docker / "Camino 2" backend), an **in-daemon Control Plane API**, a **coding-agent catalog overhaul** (Hermes / Cursor CLI / Pi), **live context-usage visibility** (CTX badges + alerts), **workgroup UI Groups** (Telegram-style sidebar rail), a **single self-contained web-server executable**, plus a deep PTY/terminal reliability and settings-persistence hardening pass.

### Added

- **Containerized coding agents (Docker / "Camino 2" backend)**: run coding agents inside Docker containers. New PTY session-backend refactor, async spawn routing, container transport backend + session-transport endpoint, a `session-bridge` crate + Docker runtime, and a DB-backed `MessageStore` + dispatcher. Adds an `ac-claude-ready` prebuilt image, a UI+CLI container runtime selector per agent, read-write mounting of enabled repos into container sessions, and container auth via copied host credentials. ([#819](https://github.com/mblua/AgentsCommander/issues/819): #823, #826, #829, #832, #834; #865, #868, #930, #935)
- **In-daemon Control Plane API server**: an HTTP control-plane API hosted in the daemon (starting with `send` + `list-peers-lean`), an enable/disable toggle, a bind/port editor, an in-app API-client mint command with Settings UI, and backend hardening. ([#791](https://github.com/mblua/AgentsCommander/issues/791), #838, #846, #853, #872)
- **Coding-agent catalog overhaul**: removed the Gemini CLI preset; added **Hermes**, **Cursor CLI**, and **Pi**; externalized the catalog to a seeded, editable backend JSON (2 phases); and added scriptable coding-agent config management via CLI. ([#766](https://github.com/mblua/AgentsCommander/issues/766), #769, #786)
- **Pi Coding Agent support**: auto-resume, use as a self-handoff-and-switch source, logical-clear → `/new` mapping, and a suggested context-badge pattern. (#1069, #1081, #1059, #1054)
- **Live context-usage visibility (CTX)**: a per-session context-usage scrape off the vt100 mirror, a sidebar **CTX badge** with a configurable Settings pattern, team context-usage alerts, and per-peer CTX percent exposed in `list-peers` / `list-peers-lean`. (#1032, #1033, #1056, #1088)
- **Workgroup UI Groups**: a Telegram-style sidebar rail that filters projects into groups, with reorder, auto-focus, edit-in-context-menu, live web↔desktop sync, and a raise-hand indicator on the group tab. ([#737](https://github.com/mblua/AgentsCommander/issues/737), #808, #810, #851, #822, #763)
- **Project seed manifest & config seeding**: a staged project seed-manifest system (core, plumbing, lifecycle-removal outcomes, conformance/scale harness), context-publication outcomes, `%USER_HOME%` expansion in seeded content, and plaintext env values (masking only `PASSWORD*` keys). (#1038, #1060, #1062, #1063, #1064, #1061, #924, #1052)
- **Single self-contained web-server executable**: the frontend `dist` is embedded into the binary. (#796)
- **Sidebar & workflow tools**: sidebar rail favorites + collapsible categories, archive/unarchive projects, a coordinator repo "Browse Main / Browse Branch" submenu, a delete-agent context-menu action, a reusable CodingAgentQuickConfiguration modal, a titlebar zoom (%) stepper, a browser web-server titlebar menu, and a Sidebar left/right option. (#965, #881, #943, #843, #975, #863, #835, #840)
- **Active-agent screenshot capture.** (#714)
- **"Non-stop" / "Alert me!" watchdog group** with Telegram / sound alerts on a working-vs-total disparity. (#777, #799)
- **CLI**: `purge-wg` one-shot workgroup purge; coordinator-scoped exact PTY text injection (including Root→coordinator); `send --confirm-timeout` with the default raised to 90s. (#885, #1057, #782)
- **Persisted raise-hand indicator** across app restarts, plus raise-hand group rules. (#747, #775)

### Changed

- **Agent template / context-lifecycle minimization** ([#1005](https://github.com/mblua/AgentsCommander/issues/1005) S1–S6): trimmed the messaging, GOLDEN RULE / write-restriction, skills-intro, and root/coordinator templates; added coordinator self-clear, durable fresh-conversation intent, and a settled live-wake path before injection.
- **Agent boundary hardening**: restrict agent reads to allowed zones (GOLDEN RULE), move the cross-workgroup boundary into the coordinator context, stop the Root Agent from consuming the global context template, and protect user-set task titles. (#923, #1030, #979, #738)
- **Coding-agent UX**: rail selection by row click, a 1/2-rail toggle for the Coding Agents screen, profile cards expanded by default, last Coding Agent + Profile shown on powered-off tiles, and onboarding that fits all options without scrolling. (#895, #1095, #790, #733, #768)
- **Removed the RTK (Rust Token Killer) integration.** (#928)
- **Docs**: document the factory-default seed tier, expose code-signing and privacy links on releases, and correct the Windows signing status. (#876, #754, #719)
- **Repo hygiene**: stop tracking `_logbooks/`, gitignore/untrack `plans/` and remove `_prototypes/`, purge explanatory comments from 56 TS/TSX files, and add a workgroup build-artifact reclaim script. (#990, #1048, #1046, #932)

### Fixed

- **Terminal reliability (the black/blank terminal)**: never gate live PTY output behind the snapshot round-trip; spawn the PTY at real size and never resize an unrendered child; PTY spawn diagnostics; cancel-safe local PTY spawn; and PTY spawn offloaded off the async runtime. (#955, #973, #942, #847, #839)
- **Settings persistence**: disk-authoritative project paths (stop the GUI clobbering CLI writes), a unique per-writer temp filename, keeping project lists disk-authoritative to stop silent session deletion, and atomic + retried git-guard writes. (#778, #774, #888, #836)
- **Container transport**: surface real startup failures, require an explicit image, redact secrets from diagnostics, translate host↔container env paths, guard the bind mount, strip the Windows verbatim prefix from mount sources, stop the stray Docker console window on Windows startup, Camino 2 hardening, and WSS TLS. (#892, #894, #993, #992, #831, #1017)
- **Sidebar / UI**: fixed first-click loss from sidebar DOM recreation, keep sidebar modals open across refresh, reset scroll to the selected project, refresh the agent list on partial-delete failure, align context-menu glyphs, close the replica context menu on pointer leave, highlight only the active project's group, align project-header search controls, keep the group rail drag alive after pointer-capture loss, and correct APPLY-TO scope counters. (#748, #710, #941, #856, #987, #977, #860, #816, #815, #800)
- **Titlebar zoom**: handle fire-and-forget zoom-apply rejections and harden against a leaked `initZoom` document listener. (#1083, #1093)
- **API server**: fix the `0.0.0.0`-bind status false-negative + readiness await, and use distinct newtypes for Web/Api handles (startup panic). (#878, #794)
- **Coordinator / CLI robustness**: prevent auto-close terminal hijack, preserve Restart-Session fresh intent against non-substantive PTY writes, ignore the team-config coordination lock, compact Git scope warnings, persist absolute + instance-relative project paths, hide the TASK section for the Root Agent, read the on-disk `--get-output` response before checking timeout, normalize Windows verbatim cwd, add a Telegram auto-close exemption, and skip the create-gate for the restart replacement create. (#1027, #871, #1070, #1072, #1077, #771, #729, #730, #817, #1101)
- **Web/desktop parity**: route web coding-agent profile commands and sync project group changes live between web and desktop. (#859, #822)
- **Repaired the agency-agents-roles skill** the indexer was silently dropping. (#909)
- **Hardened the send/messaging slice** and extracted a shared WG-replica walk-up helper. (#724, #726)
- **CI**: always report the lockfile-drift check and make test-debt comment-masking string-aware. (#1022, #801)

### Security

- **Restrict agent reads to allowed zones (GOLDEN RULE enforcement).** (#923)
- **Redact secrets from container transport diagnostics.** (#904)
- **Decouple domain logic from UI presentation values** to reduce accidental exposure surface. (#882)

## 0.9.0 – 2026-06-15

Feature release: **Project Loops** (scheduled, recurring agent runs), a public marketing-copy overhaul around the "compound your coding agents" message, OpenCode documented as usable (provider-agnostic), and a large test/CI regression-hardening pass.

### Added

- **Project Loops**: scheduled, recurring agent runs. Define a cron-style schedule that re-triggers a coordinator, workgroup, or agent; ships the scheduler backend, the sidebar UI, and scheduler safety guards. ([#354](https://github.com/mblua/AgentsCommander/issues/354))
- **Agency template install in the New Agent modal**: browse and install [@msitarzewski/agency-agents](https://github.com/msitarzewski/agency-agents) role templates directly from the create-agent flow, wired over the embedded WebSocket. ([#465](https://github.com/mblua/AgentsCommander/issues/465))
- **Semantic GUI automation bridge**: a CLI and UI context-click automation surface for deterministic, scriptable GUI interactions. ([#499](https://github.com/mblua/AgentsCommander/issues/499))
- **External link confirmation for terminal links**: clicking an external link in an xterm session now asks for confirmation before opening, in both desktop and browser modes. ([#474](https://github.com/mblua/AgentsCommander/issues/474))
- **Deterministic GUI test mode**: a fake-transport mode that makes browser and GUI flows reproducible in CI.

### Changed

- **Public marketing copy overhaul**: README and docs now lead with the "compound your coding agents" message: bring any coding agent at full power, put a Fusion team on a Loop, and let scheduled runs compound toward the best answer. Positioned around "only adds, never subtracts." ([#520](https://github.com/mblua/AgentsCommander/issues/520))
- **OpenCode documented as supported (provider-agnostic)**: OpenCode can be run today via the custom coding-agent path and pointed at any provider or model. A first-class tuned profile (its own `CodingAgentKind`, resume tokens, idle tuning) remains planned. ([#315](https://github.com/mblua/AgentsCommander/issues/315))
- **Profile modal layout**: enlarged desktop layout and fixed intermediate stacking. ([#471](https://github.com/mblua/AgentsCommander/issues/471))
- **Test and CI regression-hardening pass**: PR regression gates, GUI regression suites, PTY lifecycle coverage, mailbox wake-routing tests, close-session integration fixtures, CLI behavior contract tests, and a Windows release CLI smoke test. ([#475](https://github.com/mblua/AgentsCommander/issues/475), [#479](https://github.com/mblua/AgentsCommander/issues/479), [#485](https://github.com/mblua/AgentsCommander/issues/485))

### Fixed

- **Coordinator repo badges for discovered workgroups**: workgroups discovered on disk now show their repo badge correctly. ([#500](https://github.com/mblua/AgentsCommander/issues/500))
- **Outbound network port exhaustion**: hardened outbound network resource handling and fixed bridge shutdown and poll backoff so repeated outbound requests no longer exhaust ports. ([#501](https://github.com/mblua/AgentsCommander/issues/501), [#502](https://github.com/mblua/AgentsCommander/issues/502))
- **Frontend websocket rejections**: fixed spurious rejection of valid frontend WebSocket connections. ([#480](https://github.com/mblua/AgentsCommander/issues/480), [#491](https://github.com/mblua/AgentsCommander/issues/491))
- **Project Loops scheduler races**: scheduler safety hardening, stale-prompt pre-write race, stale-delivery revalidation, enable and disable UI refresh, and delete-modal concurrency.

### Security

- **Hardened destructive filesystem delete paths**: tightened guards around destructive delete operations and closed review gaps found during the hardening pass. ([#512](https://github.com/mblua/AgentsCommander/issues/512))

## 0.8.43 — 2026-05-27

Public-push release: repo cleanup, documentation rewrite scaffolding, and factual corrections to public copy. See umbrella issue [#313](https://github.com/mblua/AgentsCommander/issues/313).

### Added

- `ROADMAP.md` at repo root — Shipped / Planned / Considering tracked publicly, with links to GitHub issues.
- `SECURITY.md` at repo root — vulnerability reporting policy + supported versions + 90-day coordinated disclosure.
- `CHANGELOG.md` at repo root — this file.
- `.github/ISSUE_TEMPLATE/` — `bug_report.yml`, `feature_request.yml`, and `config.yml` (directs Q&A to GitHub Discussions).
- `.github/PULL_REQUEST_TEMPLATE.md` — short checklist for contributors.

### Changed

- Documentation: `ROLE_AC_BUILDER.md` moved to `docs/agent-matrix-conventions.md`.
- `.gitignore`: added `_logbooks/`; replaced hand-listed workgroup entries with a single workspace workgroup glob.
- README factual fixes:
  - Supported coding agents corrected to **Claude Code · Codex · Gemini** (was: Claude Code · Codex · OpenCode — OpenCode is not yet supported; tracked in [#315](https://github.com/mblua/AgentsCommander/issues/315)).
  - Window-model description updated to reflect the unified main window (the old "Sidebar and Terminal are independent windows" description was pre-unification).
  - Settings tab name "Dark Factory" referenced as **"Teams"** in public copy. Internal code rename is tracked in [#314](https://github.com/mblua/AgentsCommander/issues/314).
  - Release-tag example updated from the stale `v0.4.9` to the current `0.8.x` line.

### Removed

- Obsolete artifact files at repo root: `DIAG-telegram-emission.md`, `FIXES_CODEX.md`, `PLAN-telegram-bridge.md`, `agentscommander-prompt.md`, and the `_test_dark_factory/` stub directory.
- Spanish-language and obsolete plan files from `docs/`: `Descripcion.md`, `home-es.md`, `PLAN_dark_factory.md`, `PLAN_OrganigramaDF.md`, `PROMPT_Etapa2_OrganigramaDF.md`.

### Notes

- Full README rewrite, new docs prose (quickstart, concepts, comparison, troubleshooting, faq, glossary, style-guide, use-cases, integrations, agents, features, reference), Acknowledgments section, and visual assets ship in follow-up commits on the same `chore/313-public-push` branch.

## Earlier releases

For all releases before `0.8.43`, see the auto-generated changelog on the [GitHub Releases](https://github.com/mblua/AgentsCommander/releases) page.
