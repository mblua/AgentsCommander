# Agents Commander v0.52.0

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

## Included scope

- maintenance: chore(deps): upgrade Tauri to 2.13.1 and drop cargo-deny exceptions (refs #4497) ([#4497](https://github.com/mblua/AgentsCommander/issues/4497), [PR #6166](https://github.com/mblua/AgentsCommander/pull/6166))
- feature: feat(questions): group the question board by project and room with project colors (refs #5977) ([#5977](https://github.com/mblua/AgentsCommander/issues/5977), [PR #5984](https://github.com/mblua/AgentsCommander/pull/5984))
- fix: fix: log main window close path and keep one close owner (refs #5978) ([#5978](https://github.com/mblua/AgentsCommander/issues/5978), [PR #5987](https://github.com/mblua/AgentsCommander/pull/5987))
- maintenance: chore(deps): override semver to 7.8.6 for GHSA-rfgr-cjwv-66j6 (refs #5988) ([#5988](https://github.com/mblua/AgentsCommander/issues/5988), [PR #5990](https://github.com/mblua/AgentsCommander/pull/5990))
- feature: feat: reorder replica context sections and stop seeding raise-hand (refs #5991) ([#5991](https://github.com/mblua/AgentsCommander/issues/5991), [PR #5994](https://github.com/mblua/AgentsCommander/pull/5994))
- fix: fix: log main-window visibility and lifecycle to diagnose vanishing window (refs #5995) ([#5995](https://github.com/mblua/AgentsCommander/issues/5995), [PR #6001](https://github.com/mblua/AgentsCommander/pull/6001))
- feature: feat: question board keeps filters and hides archived projects (refs #6000) ([#6000](https://github.com/mblua/AgentsCommander/issues/6000), [PR #6002](https://github.com/mblua/AgentsCommander/pull/6002))
- docs: docs(testing): document the Linux desktop Rust suite with cargo-nextest (refs #6003) ([#6003](https://github.com/mblua/AgentsCommander/issues/6003), [PR #6036](https://github.com/mblua/AgentsCommander/pull/6036))
- feature: feat: question board keeps picked options and typed answers (refs #6005) ([#6005](https://github.com/mblua/AgentsCommander/issues/6005), [PR #6006](https://github.com/mblua/AgentsCommander/pull/6006))
- feature: feat: project color palette menu (refs #6007) ([#6007](https://github.com/mblua/AgentsCommander/issues/6007), [PR #6008](https://github.com/mblua/AgentsCommander/pull/6008))
- feature: feat(agent-update): turn off auto-update for pacman-managed agents (refs #6009) ([#6009](https://github.com/mblua/AgentsCommander/issues/6009), [PR #6024](https://github.com/mblua/AgentsCommander/pull/6024))
- feature: feat(sidebar): merge CTX and Resource Monitor into one menu button (refs #6020) ([#6020](https://github.com/mblua/AgentsCommander/issues/6020), [PR #6025](https://github.com/mblua/AgentsCommander/pull/6025))
- fix: fix(sidebar): close the rail context menu after 1.5 s outside (refs #6021) ([#6021](https://github.com/mblua/AgentsCommander/issues/6021), [PR #6022](https://github.com/mblua/AgentsCommander/pull/6022))
- feature: feat(questions): group cards inside their room container (refs #6029) ([#6029](https://github.com/mblua/AgentsCommander/issues/6029), [PR #6030](https://github.com/mblua/AgentsCommander/pull/6030))
- feature: feat(question-board): hide a room's questions for later (refs #6037) ([#6037](https://github.com/mblua/AgentsCommander/issues/6037), [PR #6039](https://github.com/mblua/AgentsCommander/pull/6039))
- fix: fix(mailbox): bound owned replacement wait in wake delivery (refs #6041) ([#6041](https://github.com/mblua/AgentsCommander/issues/6041), [PR #6061](https://github.com/mblua/AgentsCommander/pull/6061))
- fix: fix(selection): explain retained shutdown work per operation (refs #6045) ([#6045](https://github.com/mblua/AgentsCommander/issues/6045), [PR #6050](https://github.com/mblua/AgentsCommander/pull/6050))
- feature: feat(browser): keep the embedded page visible beside menus (refs #6048) ([#6048](https://github.com/mblua/AgentsCommander/issues/6048), [PR #6060](https://github.com/mblua/AgentsCommander/pull/6060))
- fix: fix(scripts): exclude pub(in ...) visibility from Rust dependency paths (refs #6062) ([#6062](https://github.com/mblua/AgentsCommander/issues/6062), [PR #6064](https://github.com/mblua/AgentsCommander/pull/6064))
- feature: feat(web): reveal nothing that identifies AgentsCommander without a valid token (refs #6063) ([#6063](https://github.com/mblua/AgentsCommander/issues/6063), [PR #6065](https://github.com/mblua/AgentsCommander/pull/6065))
- fix: fix(session): render project and team skills before agent skills (refs #6076) ([#6076](https://github.com/mblua/AgentsCommander/issues/6076), [PR #6078](https://github.com/mblua/AgentsCommander/pull/6078))
- maintenance: chore: remove maintainer personal data from the repository (refs #6087) ([#6087](https://github.com/mblua/AgentsCommander/issues/6087), [PR #6096](https://github.com/mblua/AgentsCommander/pull/6096))
- feature: feat(terminal): move the question board button beside Last Prompt (refs #6090) ([#6090](https://github.com/mblua/AgentsCommander/issues/6090), [PR #6092](https://github.com/mblua/AgentsCommander/pull/6092))
- fix: fix(mailbox): release the retained owner after a pre-spawn create_retained (refs #6094) ([#6094](https://github.com/mblua/AgentsCommander/issues/6094), [PR #6098](https://github.com/mblua/AgentsCommander/pull/6098))
- maintenance: chore(deps): override parse5 to ^8.1.1 for GHSA-wp8c-jm64-5g84 (refs #6108) ([#6108](https://github.com/mblua/AgentsCommander/issues/6108), [PR #6143](https://github.com/mblua/AgentsCommander/pull/6143))
- feature: feat(question-board): start the local web server for the session on click, refs #6109 ([#6109](https://github.com/mblua/AgentsCommander/issues/6109), [PR #6114](https://github.com/mblua/AgentsCommander/pull/6114))
- maintenance: chore: bump AgentsCommander to 0.52.0 (refs #6136) ([#6136](https://github.com/mblua/AgentsCommander/issues/6136), [PR #6137](https://github.com/mblua/AgentsCommander/pull/6137))
- fix: fix(browser): make room for toasts beside the in-app page (refs #6139) ([#6139](https://github.com/mblua/AgentsCommander/issues/6139), [PR #6149](https://github.com/mblua/AgentsCommander/pull/6149))
- security: fix(deps): upgrade rusqlite to 0.43.0 to patch bundled SQLite (refs #6142) ([#6142](https://github.com/mblua/AgentsCommander/issues/6142), [PR #6152](https://github.com/mblua/AgentsCommander/pull/6152))
- maintenance: chore(spec-board): remove Mermaid from the Spec Board (refs #6150) ([#6150](https://github.com/mblua/AgentsCommander/issues/6150), [PR #6163](https://github.com/mblua/AgentsCommander/pull/6163))
- fix: fix: close an unpublished launched agent and free its target after a retained wake (refs #6153) ([#6153](https://github.com/mblua/AgentsCommander/issues/6153), [PR #6157](https://github.com/mblua/AgentsCommander/pull/6157))
- maintenance: chore: move the project from Node 22 to Node 26 (refs #6154) ([#6154](https://github.com/mblua/AgentsCommander/issues/6154), [PR #6156](https://github.com/mblua/AgentsCommander/pull/6156))
- feature: feat(rooms): add an Updates view for stopped rooms and auto-hide the group rail (refs #6158) ([#6158](https://github.com/mblua/AgentsCommander/issues/6158), [PR #6159](https://github.com/mblua/AgentsCommander/pull/6159))
- maintenance: chore(deps): replace the unmaintained chrono crate with wall-clock (refs #6164) ([#6164](https://github.com/mblua/AgentsCommander/issues/6164), [PR #6190](https://github.com/mblua/AgentsCommander/pull/6190))
- feature: feat(terminal): add a Show Room button to the TASK panel (refs #6179) ([#6179](https://github.com/mblua/AgentsCommander/issues/6179), [PR #6185](https://github.com/mblua/AgentsCommander/pull/6185))
- feature: feat(questions): show URLs on the question board as links (refs #6180) ([#6180](https://github.com/mblua/AgentsCommander/issues/6180), [PR #6187](https://github.com/mblua/AgentsCommander/pull/6187))
- fix: fix(session): keep the current view when a wake leaves the selection unchanged (refs #6181) ([#6181](https://github.com/mblua/AgentsCommander/issues/6181), [PR #6191](https://github.com/mblua/AgentsCommander/pull/6191))
- feature: feat(sidebar): open the orchestrator and its menu from an Updates entry (refs #6182) ([#6182](https://github.com/mblua/AgentsCommander/issues/6182), [PR #6192](https://github.com/mblua/AgentsCommander/pull/6192))
- feature: feat(blocking-menus): publish agy folder-trust pattern (refs #6202) ([#6202](https://github.com/mblua/AgentsCommander/issues/6202), [PR #6203](https://github.com/mblua/AgentsCommander/pull/6203))
- security: chore(deps): update zbus to 5.19.2 and field-offset to 0.3.8 (refs #6204, #6212) ([#6204](https://github.com/mblua/AgentsCommander/issues/6204), [PR #6233](https://github.com/mblua/AgentsCommander/pull/6233))
- feature: feat(coding-agents): warn when the generated instructions file exceeds the agent limit (refs #6205) ([#6205](https://github.com/mblua/AgentsCommander/issues/6205), [PR #6207](https://github.com/mblua/AgentsCommander/pull/6207))
- fix: fix(session): split the Antigravity context so agy loads all of it (refs #6206) ([#6206](https://github.com/mblua/AgentsCommander/issues/6206), [PR #6210](https://github.com/mblua/AgentsCommander/pull/6210))
- fix: fix(telegram): send only assistant replies for Antigravity (agy) sessions (refs #6213) ([#6213](https://github.com/mblua/AgentsCommander/issues/6213), [PR #6214](https://github.com/mblua/AgentsCommander/pull/6214))
- feature: feat(telegram): add telegram-transfer CLI command (refs #6217) ([#6217](https://github.com/mblua/AgentsCommander/issues/6217), [PR #6218](https://github.com/mblua/AgentsCommander/pull/6218))
- feature: feat(web): add responsive 3-tab mobile web UI and WS parity refs #6219 ([#6219](https://github.com/mblua/AgentsCommander/issues/6219), [PR #6222](https://github.com/mblua/AgentsCommander/pull/6222))
- feature: feat(telegram): prepend project, room/session and live CTX % prefix to bridge output (refs #6220) ([#6220](https://github.com/mblua/AgentsCommander/issues/6220), [PR #6221](https://github.com/mblua/AgentsCommander/pull/6221))
- feature: feat(root-agent): allow verified Room orchestrators to wake Root Agent via send --mode wake (refs #6223) ([#6223](https://github.com/mblua/AgentsCommander/issues/6223), [PR #6225](https://github.com/mblua/AgentsCommander/pull/6225))
- feature: feat(settings): default coordinatorAutoCloseSkipTelegramAssigned to true (refs #6224) ([#6224](https://github.com/mblua/AgentsCommander/issues/6224), [PR #6226](https://github.com/mblua/AgentsCommander/pull/6226))
- feature: feat(question-board): pending-questions badge per project and badges that open the filtered board (refs #6227) ([#6227](https://github.com/mblua/AgentsCommander/issues/6227), [PR #6228](https://github.com/mblua/AgentsCommander/pull/6228))

## Install from npm

```text
npx --allow-scripts=@mblua/agentscommander @mblua/agentscommander@0.52.0
```

## Verification identity

- Release issue: https://github.com/mblua/AgentsCommander/issues/6231
- Reviewed evidence set: `bound by the exact release-authority-v1 review-set-sha256 field`
- Candidate assets: 17
- Predecessor: `v0.51.0`

The workflow must publish this body verbatim, make the GitHub Release public and immutable before npm, and attach provenance for the exact assets and package.
