# Agents Commander v0.50.0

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

## Included scope

- maintenance: refactor: split the 2 remaining too_many_lines production functions (#3960) ([#3960](https://github.com/mblua/AgentsCommander/issues/3960), [PR #5239](https://github.com/mblua/AgentsCommander/pull/5239))
- maintenance: test(ui): add data-ac-testid hooks for New Agent, New Team, context alerts and team rows (refs #5172) ([#5172](https://github.com/mblua/AgentsCommander/issues/5172), [PR #5271](https://github.com/mblua/AgentsCommander/pull/5271))
- maintenance: test: run cwd/env-mutating tests in child processes instead of global locks (P02, #5174) ([#5174](https://github.com/mblua/AgentsCommander/issues/5174), [PR #5245](https://github.com/mblua/AgentsCommander/pull/5245))
- fix: refactor(cli): stop panicking when stdout writes fail (P01, refs #5206) ([#5206](https://github.com/mblua/AgentsCommander/issues/5206), [PR #5238](https://github.com/mblua/AgentsCommander/pull/5238))
- docs: docs: recommend Codex Scrollback in AgentsCommander (refs #5223) ([#5223](https://github.com/mblua/AgentsCommander/issues/5223), [PR #5226](https://github.com/mblua/AgentsCommander/pull/5226))
- feature: feat(home): guided team tutorial started from Home (refs #5228) ([#5228](https://github.com/mblua/AgentsCommander/issues/5228), [PR #5270](https://github.com/mblua/AgentsCommander/pull/5270))
- maintenance: ci: run pty_authority_privacy in rust-slow-test-windows (Fable 5.2 item 84, closes #5265) ([#5265](https://github.com/mblua/AgentsCommander/issues/5265), [PR #5266](https://github.com/mblua/AgentsCommander/pull/5266))
- fix: fix(context-history): keep every filter option when a filter is active (refs #5272) ([#5272](https://github.com/mblua/AgentsCommander/issues/5272), [PR #5277](https://github.com/mblua/AgentsCommander/pull/5277))
- feature: feat(shutdown): log Unix terminating signals and shut down cleanly (refs #5275) ([#5275](https://github.com/mblua/AgentsCommander/issues/5275), [PR #5276](https://github.com/mblua/AgentsCommander/pull/5276))
- fix: fix(linux): keep IPC black-box records across instances and capture GUI stderr (refs #5279) ([#5279](https://github.com/mblua/AgentsCommander/issues/5279), [PR #5284](https://github.com/mblua/AgentsCommander/pull/5284))
- fix: fix(settings): plain message for identical coding agent profiles (refs #5280) ([#5280](https://github.com/mblua/AgentsCommander/issues/5280), [PR #5290](https://github.com/mblua/AgentsCommander/pull/5290))
- feature: feat(blocking-menus): publish claude and grok folder-trust patterns (refs #5283) ([#5283](https://github.com/mblua/AgentsCommander/issues/5283), [PR #5285](https://github.com/mblua/AgentsCommander/pull/5285))
- feature: feat(tutorials): build the first team with one message to the Root Agent (refs #5287) ([#5287](https://github.com/mblua/AgentsCommander/issues/5287), [PR #5289](https://github.com/mblua/AgentsCommander/pull/5289))
- fix: fix(settings): allow only one Coding Agent per command + envs identity (refs #5288) ([#5288](https://github.com/mblua/AgentsCommander/issues/5288), [PR #5291](https://github.com/mblua/AgentsCommander/pull/5291))
- docs: docs: add Spanish, Brazilian Portuguese and Simplified Chinese READMEs (refs #5294) ([#5294](https://github.com/mblua/AgentsCommander/issues/5294), [PR #5301](https://github.com/mblua/AgentsCommander/pull/5301))
- maintenance: refactor(sanitize): sidebar a11y roles and labels, S6848/S6853 (#5295) ([#5295](https://github.com/mblua/AgentsCommander/issues/5295), [PR #5296](https://github.com/mblua/AgentsCommander/pull/5296))
- feature: feat(sidebar): offer Unleash on agents without a session (refs #5328) ([#5328](https://github.com/mblua/AgentsCommander/issues/5328), [PR #5332](https://github.com/mblua/AgentsCommander/pull/5332))
- feature: feat: language selectors, Spanish status bar and Welcome dialog (refs #5329) ([#5329](https://github.com/mblua/AgentsCommander/issues/5329), [PR #5337](https://github.com/mblua/AgentsCommander/pull/5337))
- feature: feat(sidebar): open the project folder from the project menu (refs #5333) ([#5333](https://github.com/mblua/AgentsCommander/issues/5333), [PR #5334](https://github.com/mblua/AgentsCommander/pull/5334))
- feature: feat(cli): restrict close-session authority to Root and own-room orchestrators (refs #5335) ([#5335](https://github.com/mblua/AgentsCommander/issues/5335), [PR #5345](https://github.com/mblua/AgentsCommander/pull/5345))
- feature: feat(settings): default roomNumberMask to "##" for new installs (refs #5338) ([#5338](https://github.com/mblua/AgentsCommander/issues/5338), [PR #5340](https://github.com/mblua/AgentsCommander/pull/5340))
- maintenance: fix(deps): clear npm audit advisories (refs #5341) ([#5341](https://github.com/mblua/AgentsCommander/issues/5341), [PR #5342](https://github.com/mblua/AgentsCommander/pull/5342))
- maintenance: chore(deps): bump yanked pin-project-lite to 0.2.19 (refs #5343) ([#5343](https://github.com/mblua/AgentsCommander/issues/5343), [PR #5346](https://github.com/mblua/AgentsCommander/pull/5346))
- security: fix(deps): bump dompurify to 3.5.1 for GHSA-hrxw-jjj6-2g2j (refs #5351) ([#5351](https://github.com/mblua/AgentsCommander/issues/5351), [PR #5352](https://github.com/mblua/AgentsCommander/pull/5352))

## Install from npm

```text
npx --allow-scripts=@mblua/agentscommander @mblua/agentscommander@0.50.0
```

## Verification identity

- Release issue: https://github.com/mblua/AgentsCommander/issues/5348
- Reviewed evidence set: `bound by the exact release-authority-v1 review-set-sha256 field`
- Candidate assets: 17
- Predecessor: `v0.49.0`

The workflow must publish this body verbatim, make the GitHub Release public and immutable before npm, and attach provenance for the exact assets and package.
