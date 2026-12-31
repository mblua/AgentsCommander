# Release preparation plan: v0.51.0

Status: `REVIEW_REQUIRED`. This generated bundle is not approval to implement, tag, publish, release, or deploy.

Repository: `mblua/AgentsCommander`  
Release issue: https://github.com/mblua/AgentsCommander/issues/5980  
Candidate: `0.51.0` / `v0.51.0`  
Planning base: `a3be1ba73444a72037048f14be265d04e377d530`  
Predecessor: `v0.50.0`

## 1. Exact review identity

The reviewed object is the complete generated bundle. Certify the exact `SHA256SUMS` bytes and separately record its SHA-256. No artifact may be regenerated, reformatted, or copied through a newline-changing tool after certification.

The annotated-tag message is the exact bytes of `release-authority-v1.txt`. Its `review-set-sha256` binds the plan, evidence manifest, changelog input, Release body, and both asset ledgers without a circular self-hash. The candidate tree must contain every bundle file at `docs/releases/v0.51.0/` before tagging.

### review-set-v1 byte construction

The authoritative machine-readable recipe is `input-manifest.v1.json.contracts.reviewSet` with schema `prepare-agentscommander-release/review-set/v1`. Recompute it as follows; do not hardcode the candidate digest:

1. Read these basenames in this exact order, with no directory prefix:

```text
CHANGELOG.release.md
candidate-assets.v1.json
input-manifest.v1.json
predecessor-assets.v1.json
release-body.md
release-plan.md
```

2. Each file input is its exact emitted UTF-8 byte sequence. Perform no parsing, reserialization, Unicode normalization, or line-ending conversion. Text permits LF byte `0a` only, forbids a BOM and CR, and ends in exactly one LF. Generated JSON is already canonical: keys recursively sorted by ECMAScript UTF-16 string order, `JSON.stringify(value, null, 2)`, then one LF.
3. For each file, compute SHA-256 over those exact bytes and encode the digest as 64 lowercase hexadecimal ASCII bytes.
4. Serialize one record as `digest || 0x20 0x20 || UTF-8 basename || 0x0a`. There is no preamble, postamble, NUL, inter-record data, or length prefix. Concatenate records directly in the stated order; the last record retains its LF.
5. SHA-256 the complete concatenated record bytes and encode the result as 64 lowercase hexadecimal characters. That value must equal the sole `review-set-sha256` field in `release-authority-v1.txt`.

Positive conformance vector:

- `alpha.txt`: content base64 `YWxwaGEK`; SHA-256 `b6a98d9ce9a2d9149288fa3df42d377c3e42737afdcdaf714e33c0a100b51060`
- `beta.json`: content base64 `e30K`; SHA-256 `ca3d163bab055381827226140568f3bef7eaac187cebd76878e0b63e9e442356`

- exact order: `alpha.txt -> beta.json`
- serialized record bytes, base64: `YjZhOThkOWNlOWEyZDkxNDkyODhmYTNkZjQyZDM3N2MzZTQyNzM3YWZkY2RhZjcxNGUzM2MwYTEwMGI1MTA2MCAgYWxwaGEudHh0CmNhM2QxNjNiYWIwNTUzODE4MjcyMjYxNDA1NjhmM2JlZjdlYWFjMTg3Y2ViZDc2ODc4ZTBiNjNlOWU0NDIzNTYgIGJldGEuanNvbgo=`
- expected review-set SHA-256: `9d3945ec3d10e79abc60f28fd95e94cfb9d7f6b95ade412ea7bac4c138956ff8`

An implementation must first reproduce every vector byte and digest, then compute the candidate digest from candidate-tree files. A vector mismatch, different order, changed file byte, one-space separator, CRLF terminator, prefix, suffix, or normalization is fatal.

Generated evidence paths allowed in the hardening PR:

- `docs/releases/v0.51.0/CHANGELOG.release.md`
- `docs/releases/v0.51.0/candidate-assets.v1.json`
- `docs/releases/v0.51.0/input-manifest.v1.json`
- `docs/releases/v0.51.0/predecessor-assets.v1.json`
- `docs/releases/v0.51.0/release-authority-v1.txt`
- `docs/releases/v0.51.0/release-body.md`
- `docs/releases/v0.51.0/release-plan.md`
- `docs/releases/v0.51.0/SHA256SUMS`

The hardening allowlist is closed at the release workflow plus these evidence paths. No release-hardening plan file is part of the contract: AgentsCommander issue #2183 removed `plans/` from the repository and dropped the derived plan route with it. Any implementation record is governance content kept outside the repository, and this bundle never hashes or incorporates it.

## 2. Frozen read-only facts

- Git remote main and GitHub API agree at `a3be1ba73444a72037048f14be265d04e377d530`.
- Ordered planning-base parents: [617eb17690a641065426c054bf24871d3135776d, 62c95851887f908b5c606b36ed6e67dd7d52ecca].
- Base `.github/workflows/release.yml` blob: `bf5e5605952915b14fb6145c6bb0d4ee54ee1e44`; content SHA-256: `270320a6185e9d2e566f7a95c8cb0766bb56ef56854b5f4d2785bbd2e541373b`.
- Predecessor annotated object: `33572d2d60cd8ff780d098d50ebfb97cdeec520a`; peeled commit: `b5f1cbcb1bc5264ad9144b58eb79cf1194163aa2`.
- Predecessor immutable GitHub Release id: `469137914`.
- npm latest: `0.49.0`; candidate tag, Release, and npm version are absent at both discovery snapshots.
- Ruleset/reviewer authority: rules require approval; `mblua` has the documented admin exception only for unavailable self-review after every check passes.
- Tag immutability/binding policy: the repository lacks a selected tag-protection guarantee, so every job/rerun and final verifier fail on any object/peeled movement.
- Release asset upload design: direct uploader jobs receive job-local contents: write and no id-token.
- Frozen GitHub CLI: `gh 2.107.0`, archive `gh_2.107.0_linux_amd64.tar.gz`, SHA-256 `3ff57ee1d323cf8ccb836f8fa4e59b9490aec0ebf596478e90f2ddd796bbb270`.

Resolved action pins:

- `actions/checkout@fbc6f3992d24b796d5a048ff273f7fcc4a7b6c09` (discovered from `fbc6f3992d24b796d5a048ff273f7fcc4a7b6c09`)
- `actions/setup-node@a0853c24544627f65ddf259abe73b1d18a591444` (discovered from `a0853c24544627f65ddf259abe73b1d18a591444`)
- `actions/upload-artifact@043fb46d1a93c77aae656e7c1c64a875d1fc6a0a` (discovered from `043fb46d1a93c77aae656e7c1c64a875d1fc6a0a`)
- `dtolnay/rust-toolchain@4360b52568e2003a75bf9bc1d59f33a8e3fc893c` (discovered from `4360b52568e2003a75bf9bc1d59f33a8e3fc893c`)
- `swatinem/rust-cache@6323deb102c322ba6fcbdcafc7e3dddab59af2b6` (discovered from `6323deb102c322ba6fcbdcafc7e3dddab59af2b6`)
- `tauri-apps/tauri-action@84b9d35b5fc46c1e45415bdb6144030364f7ebc5` (discovered from `84b9d35b5fc46c1e45415bdb6144030364f7ebc5`)

Current version surfaces to advance with the repository's version tool:

- `package.json` `/version`: `0.50.0` (blob `01adec2e90cdefe857ce7700e910eacb20c0886e`)
- `package-lock.json` `/version`: `0.50.0` (blob `ee5b1329ef02343a902b256bbc65872b2cb19de0`)
- `package-lock.json` `/packages//version`: `0.50.0` (blob `ee5b1329ef02343a902b256bbc65872b2cb19de0`)
- `npm/package.json` `/version`: `0.50.0` (blob `ac471b930c50139f19d0fd092c99b8cb8190009c`)
- `npm/install.js` `const VERSION`: `0.50.0` (blob `43ba4d674655c1630a4bf350c5ea80fe0da7794e`)
- `src-tauri/Cargo.toml` `[package].version`: `0.50.0` (blob `b23682fd118e0a23d02607e4150be22e5de2d01e`)
- `Cargo.lock` `agentscommander.version`: `0.50.0` (blob `e19400ebf81309e487fafe4a3837260272aa6256`)
- `src-tauri/tauri.conf.json` `/version`: `0.50.0` (blob `a433889946a4af28d2157c7d67736c9a483ee409`)

Approved scope:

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

## 3. One mandatory order

Perform these stages exactly once and in this order:

1. Freeze the exact evidence and generated bundle.
2. Obtain WG33 cold-plan `PASS` on the exact `SHA256SUMS` identity.
3. Certify the exact bytes and record the `SHA256SUMS` SHA-256.
4. Obtain explicit human approval naming that exact hash.
5. Purge the planning context required by the implementation workflow.
6. Cold-implement the generic release hardening and exact evidence bundle; independently review the exact PR head; merge it through the protected branch.
7. Create the version/evidence PR from that exact hardening merge, move the approved Unreleased changelog bytes, run the repository version tool, independently review the exact PR head, and merge it through the protected branch.
8. Run final authority, topology, package, workflow, collision, and remote-main gates.
9. Create and push one annotated tag with the exact `release-authority-v1.txt` payload.
10. Verify the GitHub workflow, immutable public Release, npm package/provenance/install, and destination executable.

No implementation, PR, merge, tag, or publication occurs before steps 1-5. There is no second hardening or version merge later in the sequence.

## 4. Planning-base gate

Before implementation, independently query remote main through raw Git and the GitHub ref API. Both must equal `a3be1ba73444a72037048f14be265d04e377d530`; the GitHub commit API must return the ordered parent list [617eb17690a641065426c054bf24871d3135776d, 62c95851887f908b5c606b36ed6e67dd7d52ecca]; the contents API must return workflow blob `bf5e5605952915b14fb6145c6bb0d4ee54ee1e44`. Any mismatch is `FROZEN_INPUT_CHANGED`: discard the bundle and run the generator again from a new config/output path.

This gate is not reused after required merges. Later gates bind `FINAL_CANDIDATE_MAIN` instead.

## 5. Hardening PR contract

Branch from the exact planning base. The exact changed-path allowlist is:

```text
.github/workflows/release.yml
docs/releases/v0.51.0/CHANGELOG.release.md
docs/releases/v0.51.0/candidate-assets.v1.json
docs/releases/v0.51.0/input-manifest.v1.json
docs/releases/v0.51.0/predecessor-assets.v1.json
docs/releases/v0.51.0/release-authority-v1.txt
docs/releases/v0.51.0/release-body.md
docs/releases/v0.51.0/release-plan.md
docs/releases/v0.51.0/SHA256SUMS
```

The allowlist is closed: no wildcard and no other changed path is permitted. Its final entry is the canonical plan path derived solely from the release issue number and candidate version; it is not a bundle artifact. The bundle files must be copied byte-for-byte from the reviewed output and verified against `SHA256SUMS` on the PR head. The workflow implementation must be generic for every normal `vX.Y.Z`; candidate-specific values live only in `docs/releases/$TAG/`.

For the selected merge method, record `HARDENING_HEAD` only after exact-head review. After protected merge, require a two-parent merge commit and assert the ordered parent vector is exactly:

```text
[a3be1ba73444a72037048f14be265d04e377d530, HARDENING_HEAD]
```

Set `HARDENING_MERGE_SHA` to that merge commit. A squash, rebase, reversed parent order, extra parent, or intervening main commit invalidates this bundle.

### Generic workflow bootstrap in every job

Every job checks out the pushed tag with full history before useful work. Its first executable step must implement assertions equivalent to:

```bash
set -euo pipefail
test "$GITHUB_REF_TYPE" = "tag"
test "$GITHUB_REF_NAME" = "${GITHUB_REF#refs/tags/}"
TAG="$GITHUB_REF_NAME"
[[ "$TAG" =~ ^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]
HEAD_COMMIT="$(git rev-parse 'HEAD^{commit}')"
PEELED_COMMIT="$(git rev-parse "$TAG^{}")"
TAG_OBJECT="$(git rev-parse "$TAG^{tag}")"
test "$GITHUB_SHA" = "${{ github.sha }}"
test "$GITHUB_SHA" = "$HEAD_COMMIT"
test "$HEAD_COMMIT" = "$PEELED_COMMIT"
test "$TAG_OBJECT" != "$PEELED_COMMIT"
mapfile -t REMOTE_TAG < <(git ls-remote origin "refs/tags/$TAG" "refs/tags/$TAG^{}")
test "${#REMOTE_TAG[@]}" -eq 2
printf '%s\n' "${REMOTE_TAG[@]}" | grep -Fx "$TAG_OBJECT"$'\t'"refs/tags/$TAG"
printf '%s\n' "${REMOTE_TAG[@]}" | grep -Fx "$PEELED_COMMIT"$'\t'"refs/tags/$TAG^{}"
```

`GITHUB_SHA`, `${{ github.sha }}`, `HEAD`, and the peeled commit are one identity. The annotated object is a second identity. `guard` exports both; every later job compares its local and remote pair to those immutable outputs. Printing the pair without assertions is forbidden.

The strict `release-authority-v1` parser must reject reordered, missing, extra, duplicate, unknown, or malformed fields; recompute the review-set digest from candidate-tree files; and compare every base/predecessor/source/policy value with the manifest.

### Tag-state semantics

- Before tag creation only: candidate absence is required across remote Git, GitHub Releases, and npm.
- In the tag workflow and every rerun: absence is failure. Exactly one existing annotated-object record and one peeled record must equal the guard pair and canonical payload.
- A different object on the same peeled commit is a moved tag and fails.

No claim of “no bypass” or immutable ref is allowed. Bind the tag equivalently by exporting the exact annotated-object/peeled pair from guard, re-querying and asserting it before useful work in every job/rerun, and repeating it after workflow completion. Any movement invalidates the run and requires a new version if publication occurred.

### Release construction and permissions

Keep this order:

```text
guard -> platform producers -> checksums -> publish-github -> publish-npm
```

`publish-github` makes the Release public only after the exact 17-entry candidate ledger, SHA-256 file, downloadable required assets, and attestations verify. `publish-npm` runs only after the GitHub Release is public and immutable. Use string-valued `make_latest: 'true'`.

`build`, `checksums`, and `publish-github` each receive job-local `contents: write` because they directly upload or mutate Release assets/state; none receives `id-token`.

Only `publish-npm` receives `id-token: write`; it receives `contents: read`, uses `actions/setup-node` at an immutable commit with `node-version: 22` and `registry-url: https://registry.npmjs.org`, installs exact npm `12.2.3`, asserts both versions, and publishes with provenance. It must fail if `NODE_AUTH_TOKEN`, `NPM_TOKEN`, or the legacy package token is present. No other job receives OIDC.

Jobs that run GitHub attestation verification receive `attestations: read` and explicit `GH_TOKEN: ${{ github.token }}`. Before either attestation path, download only `gh_2.107.0_linux_amd64.tar.gz`, verify SHA-256 `3ff57ee1d323cf8ccb836f8fa4e59b9490aec0ebf596478e90f2ddd796bbb270`, install from that verified archive, and require `gh version 2.107.0` before use.

Each macOS architecture is built once. The raw binary, app archive, and installer for that architecture must derive from that one build and one recorded digest manifest; no second macOS build may generate a competing asset.

Derive the immediate predecessor dynamically by strict normal-SemVer comparison, then require its exact annotated object, peeled commit, immutable public Release, and asset ledger. Do not use mutable `latest` alone as predecessor authority.

### Changelog and Release body

Replace the exact current `Unreleased` body once: remove it from `Unreleased` and insert it under `## 0.51.0`. The expected complete result is `CHANGELOG.release.md`; use `release-body.md` verbatim for the GitHub Release. Duplicate or residual copies fail.

Every version-side scope/changelog declaration below is mandatory; a missing scope issue, summary substring, changelog substring, or whole-word alternative fails closed:

- No release-specific scope/changelog semantic assertions are declared.

### Package and asset gates

Run the repository version tool for `0.51.0`; do not hand-edit version surfaces. Require all eight parsed surfaces to equal the candidate on the version PR head. Run `npm pack --dry-run`, create the tarball, inspect it, and smoke-install from that exact tarball before tagging.

Predecessor ledger: exactly 17 unique uploaded nonempty assets. Candidate ledger: exactly 17 unique names derived from predecessor version substitution plus exactly these declared candidate-only assets:

- No candidate-only assets are declared.

Any missing, extra, duplicate, zero-size, digest mismatch, producer mismatch, or name mismatch fails.

## 6. Version/evidence PR and exact topology

Branch from exactly `HARDENING_MERGE_SHA`. The exact changed-path allowlist is:

```text
CHANGELOG.md
package.json
package-lock.json
npm/package.json
npm/install.js
src-tauri/Cargo.toml
Cargo.lock
src-tauri/tauri.conf.json
```

The root `CHANGELOG.md` must equal generated `CHANGELOG.release.md`. All generated evidence already committed by the hardening PR remains byte-identical. Record `VERSION_HEAD` only after exact-head review and every required check/version-sync/package gate passes.

After protected merge, require a two-parent merge commit and assert the ordered parent vector is exactly:

```text
[HARDENING_MERGE_SHA, VERSION_HEAD]
```

Set `VERSION_MERGE_SHA` and `FINAL_CANDIDATE_MAIN` to that commit. Ancestry alone is insufficient.

The repository currently has no second eligible identity. After every required check and version-sync passes on the exact head, `mblua` may use the documented admin merge path solely to satisfy unavailable self-review. Admin authority must never override a failed, missing, pending, or stale check.

## 7. Final pre-tag gates

Immediately before tagging, all of these must pass against fresh remote/API state:

- remote main and GitHub default-branch ref both equal `FINAL_CANDIDATE_MAIN`, not the old planning base;
- exact hardening and version ordered parent vectors match section 5 and 6;
- the workflow and generated bundle exist at the final candidate with exact reviewed hashes;
- workflow parser/permissions/action/CLI/npm/attestation fixtures pass;
- every version/package/changelog/asset contract passes;
- candidate tag, Release, and npm version remain unambiguously absent;
- required status checks passed on each exact reviewed PR head;
- review authority matches the documented policy, with no unmodeled bypass.

Any failure spends no version: stop without creating a tag.

## 8. Annotated tag and executable post-push proof

After explicit authorization, create one annotated tag at `FINAL_CANDIDATE_MAIN` using the exact `docs/releases/v0.51.0/release-authority-v1.txt` bytes. Before push, require the local tag object type to be `tag`, its payload to match byte-for-byte, and its peeled commit to equal `FINAL_CANDIDATE_MAIN`.

After push, resolve the two remote records and execute exact assertions against the local annotated object and peeled commit. Do not merely display them. A missing record, extra record, changed object, or changed peeled commit stops all later claims.

The tag workflow then applies the every-job bootstrap, reuses only the exact draft for the exact tag on rerun, uploads/verifies the exact ledger, makes the Release immutable and public before npm, publishes npm once with provenance, and performs a clean install from the registry.

## 9. Recovery and completion

- Before GitHub publication, a failed run may resume only with the exact same annotated-object/peeled pair, payload, final candidate, draft id, and asset digests.
- After an immutable public Release exists, never delete, replace, or recreate it. If npm is absent, resume only the npm job from the exact verified Release and package tarball.
- If npm already contains the version, require exact repository/tag/provenance/tarball identity; otherwise stop for a new version.
- Never use `--clobber` to hide a digest mismatch. Idempotent overwrite is allowed only when the existing asset already belongs to the same guarded draft and the replacement digest is the exact expected digest.

Completion requires all 17 candidate assets and checksums, a public immutable GitHub Release, verified attestations, npm dist-tag/version/provenance/signature, clean npm install, and the destination executable reporting `0.51.0`. WG23 independently repeats GitHub/npm/executable verification before declaring the release complete.

## 10. Required negative suite

The workflow and preparation generator must reject: event SHA equated to tag object; missing candidate-tree evidence; a missing, changed, wildcarded, duplicated, or extra canonical-plan allowlist route; canonical-plan entry into `review-set-v1`, `SHA256SUMS`, or the bundle archive; a caller-supplied canonical-plan config key; reordered/duplicated execution; stale planning-base final gate; ancestry-only topology; absent/moved/lightweight/duplicate tag records; post-tag absence semantics; insufficient uploader permission or excess OIDC; duplicated/weakened changelog; mutable/mismatched GitHub CLI; missing npm registry/version/token gates; unsatisfied reviewer authority; malformed manifests/payloads; changed main; candidate collisions; ambiguous GitHub/npm errors; duplicate/missing/extra assets or facts; path traversal; output escape; caller-controlled CLI fixture injection; credential material in any input/evidence/error/artifact; and wrong `review-set-v1` order, byte, separator, terminator, or length-prefix semantics.
