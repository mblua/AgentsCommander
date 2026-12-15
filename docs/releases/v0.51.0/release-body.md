# Agents Commander v0.51.0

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

## Included scope

- maintenance: fix(tests): stop copying the debug binary per CLI test, sweep killed runs (refs #4932) ([#4932](https://github.com/mblua/AgentsCommander/issues/4932), [PR #5741](https://github.com/mblua/AgentsCommander/pull/5741))
- maintenance: refactor: textos-historicos-root (#5017) ([#5017](https://github.com/mblua/AgentsCommander/issues/5017), [PR #5894](https://github.com/mblua/AgentsCommander/pull/5894))
- maintenance: refactor(settings): type SettingsModal store setters without any (refs #5083) ([#5083](https://github.com/mblua/AgentsCommander/issues/5083), [PR #5740](https://github.com/mblua/AgentsCommander/pull/5740))
- maintenance: ci(version-sync): run Tauri alignment checker tests and trigger on its scripts (refs #5153) ([#5153](https://github.com/mblua/AgentsCommander/issues/5153), [PR #5739](https://github.com/mblua/AgentsCommander/pull/5739))
- docs: docs(quickstart): create agents and install templates before the team (refs #5171 #5170) ([#5171](https://github.com/mblua/AgentsCommander/issues/5171), [PR #5735](https://github.com/mblua/AgentsCommander/pull/5735))
- maintenance: refactor: make long Tauri commands thin adapters, batch 1 (refs #5236) ([#5236](https://github.com/mblua/AgentsCommander/issues/5236), [PR #5241](https://github.com/mblua/AgentsCommander/pull/5241))
- docs: docs(context-tracking): explain that each coding agent must show its context usage (refs #5273) ([#5273](https://github.com/mblua/AgentsCommander/issues/5273), [PR #5732](https://github.com/mblua/AgentsCommander/pull/5732))
- fix: fix(tutorial): point the last step at a visible target in every sidebar style (refs #5278) ([#5278](https://github.com/mblua/AgentsCommander/issues/5278), [PR #5641](https://github.com/mblua/AgentsCommander/pull/5641))
- docs: docs(testing): document testable Root Agent hook error (refs #5292) ([#5292](https://github.com/mblua/AgentsCommander/issues/5292), [PR #5919](https://github.com/mblua/AgentsCommander/pull/5919))
- fix: fix(toasts): success green, warnings yellow, errors red (refs #5336) ([#5336](https://github.com/mblua/AgentsCommander/issues/5336), [PR #5392](https://github.com/mblua/AgentsCommander/pull/5392))
- feature: feat: reject duplicate project folder names (refs #5339) ([#5339](https://github.com/mblua/AgentsCommander/issues/5339), [PR #5356](https://github.com/mblua/AgentsCommander/pull/5356))
- fix: fix(toasts): blocked-menu and busy Unleash notices render as warnings (refs #5742) ([#5742](https://github.com/mblua/AgentsCommander/issues/5742), [PR #5744](https://github.com/mblua/AgentsCommander/pull/5744))
- docs: docs(toasts): document warning toasts and the three-tier eviction rule (refs #5743) ([#5743](https://github.com/mblua/AgentsCommander/issues/5743), [PR #5745](https://github.com/mblua/AgentsCommander/pull/5745))
- feature: feat(coding-agent): manage profiles from the CLI (refs #5794) ([#5794](https://github.com/mblua/AgentsCommander/issues/5794), [PR #5841](https://github.com/mblua/AgentsCommander/pull/5841))
- security: fix(deps): bump serde_json to 1.0.157 (RUSTSEC-2026-0649/0650) ([#5882](https://github.com/mblua/AgentsCommander/issues/5882), [PR #5883](https://github.com/mblua/AgentsCommander/pull/5883))
- feature: feat: question board for agent questions (refs #5886) ([#5886](https://github.com/mblua/AgentsCommander/issues/5886), [PR #5895](https://github.com/mblua/AgentsCommander/pull/5895))
- security: fix: align diagnostic fixture lock with root Cargo.lock after serde_json bump ([#5888](https://github.com/mblua/AgentsCommander/issues/5888), [PR #5889](https://github.com/mblua/AgentsCommander/pull/5889))
- feature: feat(blocking-menus): publish claude response-stopped-arriving notice (refs #5896) ([#5896](https://github.com/mblua/AgentsCommander/issues/5896), [PR #5897](https://github.com/mblua/AgentsCommander/pull/5897))
- maintenance: chore(deps): bump yanked serde to 1.0.230 (refs #5898) ([#5898](https://github.com/mblua/AgentsCommander/issues/5898), [PR #5911](https://github.com/mblua/AgentsCommander/pull/5911))
- fix: fix(web-browser): embed the page in the main window on Linux (refs #5899) ([#5899](https://github.com/mblua/AgentsCommander/issues/5899), [PR #5909](https://github.com/mblua/AgentsCommander/pull/5909))
- fix: fix(question-board): queue board notices until injection is unblocked (refs #5904) ([#5904](https://github.com/mblua/AgentsCommander/issues/5904), [PR #5906](https://github.com/mblua/AgentsCommander/pull/5906))
- fix: fix(cli): accept leading-dash values for coding-agent label and notes (refs #5907) ([#5907](https://github.com/mblua/AgentsCommander/issues/5907), [PR #5908](https://github.com/mblua/AgentsCommander/pull/5908))
- fix: fix(settings): release a profile set when no coding agent references it (refs #5910) ([#5910](https://github.com/mblua/AgentsCommander/issues/5910), [PR #5913](https://github.com/mblua/AgentsCommander/pull/5913))
- feature: feat(settings): backfill default project skills with per-skill opt-outs (refs #5914) ([#5914](https://github.com/mblua/AgentsCommander/issues/5914), [PR #5926](https://github.com/mblua/AgentsCommander/pull/5926))
- feature: feat(questions): Shift+Enter sends the answer and all text is selectable (refs #5915) ([#5915](https://github.com/mblua/AgentsCommander/issues/5915), [PR #5916](https://github.com/mblua/AgentsCommander/pull/5916))
- feature: feat(ui): move the theme toggle next to the screenshot camera (refs #5917) ([#5917](https://github.com/mblua/AgentsCommander/issues/5917), [PR #5922](https://github.com/mblua/AgentsCommander/pull/5922))
- fix: fix(browser): keep the Web Server menu accessible over embedded pages (refs #5918) ([#5918](https://github.com/mblua/AgentsCommander/issues/5918), [PR #5920](https://github.com/mblua/AgentsCommander/pull/5920))
- maintenance: feat(questions): semantic ui-* driver reach and data-ac-testid targets (refs #5921) ([#5921](https://github.com/mblua/AgentsCommander/issues/5921), [PR #5930](https://github.com/mblua/AgentsCommander/pull/5930))
- feature: feat(settings): add Feature flags category for hidden switches (refs #5923) ([#5923](https://github.com/mblua/AgentsCommander/issues/5923), [PR #5928](https://github.com/mblua/AgentsCommander/pull/5928))
- feature: feat(ui): show the destination theme on the light/dark toggle (refs #5924) ([#5924](https://github.com/mblua/AgentsCommander/issues/5924), [PR #5931](https://github.com/mblua/AgentsCommander/pull/5931))
- fix: fix: response close default and minimum to 60s (refs #5925) ([#5925](https://github.com/mblua/AgentsCommander/issues/5925), [PR #5927](https://github.com/mblua/AgentsCommander/pull/5927))
- maintenance: refactor(cycles): reduce the largest Rust cycle from 280 to 223 modules (refs #5929) ([#5929](https://github.com/mblua/AgentsCommander/issues/5929), [PR #5937](https://github.com/mblua/AgentsCommander/pull/5937))
- feature: feat(claude): cardano-style status line with kept context detection (refs #5932) ([#5932](https://github.com/mblua/AgentsCommander/issues/5932), [PR #5934](https://github.com/mblua/AgentsCommander/pull/5934))
- maintenance: refactor(auth): share Rust token comparison logic (refs #5939) ([#5939](https://github.com/mblua/AgentsCommander/issues/5939), [PR #5940](https://github.com/mblua/AgentsCommander/pull/5940))
- feature: feat(questions): group by project, show IDs and support zoom and chat shortcuts (refs #5941) ([#5941](https://github.com/mblua/AgentsCommander/issues/5941), [PR #5945](https://github.com/mblua/AgentsCommander/pull/5945))
- maintenance: refactor: isolate screenshot hotkey syntax to shrink Rust cycles (refs #5943) ([#5943](https://github.com/mblua/AgentsCommander/issues/5943), [PR #5944](https://github.com/mblua/AgentsCommander/pull/5944))
- maintenance: refactor(pty): break the typing hold dependency cycle (refs #5946) ([#5946](https://github.com/mblua/AgentsCommander/issues/5946), [PR #5951](https://github.com/mblua/AgentsCommander/pull/5951))
- maintenance: refactor(pty): reduce the project archive dependency cycle (refs #5947) ([#5947](https://github.com/mblua/AgentsCommander/issues/5947), [PR #5948](https://github.com/mblua/AgentsCommander/pull/5948))
- maintenance: refactor: eliminate the terminal snapshot dependency cycle (refs #5952) ([#5952](https://github.com/mblua/AgentsCommander/issues/5952), [PR #5953](https://github.com/mblua/AgentsCommander/pull/5953))
- fix: fix(loops): coalesce a pending loop run once per new due slot (refs #5954) ([#5954](https://github.com/mblua/AgentsCommander/issues/5954), [PR #5956](https://github.com/mblua/AgentsCommander/pull/5956))
- maintenance: refactor: eliminate the session command dependency cycle (refs #5955) ([#5955](https://github.com/mblua/AgentsCommander/issues/5955), [PR #5958](https://github.com/mblua/AgentsCommander/pull/5958))
- feature: feat(loops): create Loops from the orchestrator menu with a Schedule cron helper (refs #5957) ([#5957](https://github.com/mblua/AgentsCommander/issues/5957), [PR #5961](https://github.com/mblua/AgentsCommander/pull/5961))
- maintenance: refactor: eliminate the session selection dependency cycle (refs #5959) ([#5959](https://github.com/mblua/AgentsCommander/issues/5959), [PR #5963](https://github.com/mblua/AgentsCommander/pull/5963))
- feature: feat(sidebar): per-room question badge on orchestrator cards refs #5962 ([#5962](https://github.com/mblua/AgentsCommander/issues/5962), [PR #5964](https://github.com/mblua/AgentsCommander/pull/5964))
- feature: feat(question-board): toolbar bubble button with blocking status (refs #5965) ([#5965](https://github.com/mblua/AgentsCommander/issues/5965), [PR #5969](https://github.com/mblua/AgentsCommander/pull/5969))
- maintenance: refactor(pty): break the remote watcher dependency cycle (#5966) ([#5966](https://github.com/mblua/AgentsCommander/issues/5966), [PR #5967](https://github.com/mblua/AgentsCommander/pull/5967))
- maintenance: refactor(agent-update): break the agent update dependency cycle (#5968) ([#5968](https://github.com/mblua/AgentsCommander/issues/5968), [PR #5970](https://github.com/mblua/AgentsCommander/pull/5970))
- maintenance: refactor: eliminate the 5-module Rust screenshot dependency cycle (refs #5971) ([#5971](https://github.com/mblua/AgentsCommander/issues/5971), [PR #5972](https://github.com/mblua/AgentsCommander/pull/5972))
- fix: fix(web): route set_theme_light so the browser theme toggle works (refs #5973) ([#5973](https://github.com/mblua/AgentsCommander/issues/5973), [PR #5974](https://github.com/mblua/AgentsCommander/pull/5974))
- maintenance: refactor: break the Windows-only screenshot -> api module cycle (refs #5975) ([#5975](https://github.com/mblua/AgentsCommander/issues/5975), [PR #5976](https://github.com/mblua/AgentsCommander/pull/5976))

## Install from npm

```text
npx --allow-scripts=@mblua/agentscommander @mblua/agentscommander@0.51.0
```

## Verification identity

- Release issue: https://github.com/mblua/AgentsCommander/issues/5980
- Reviewed evidence set: `bound by the exact release-authority-v1 review-set-sha256 field`
- Candidate assets: 17
- Predecessor: `v0.50.0`

The workflow must publish this body verbatim, make the GitHub Release public and immutable before npm, and attach provenance for the exact assets and package.
