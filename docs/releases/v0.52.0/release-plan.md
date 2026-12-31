# Release preparation plan: v0.52.0

Status: `REVIEW_REQUIRED`. This generated bundle is not approval to implement, tag, publish, release, or deploy.

Repository: `mblua/AgentsCommander`  
Release issue: https://github.com/mblua/AgentsCommander/issues/6231  
Candidate: `0.52.0` / `v0.52.0`  
Planning base: `0ced1aab9e7786761e00d1ee1aeb2235d85d0ac3`  
Predecessor: `v0.51.0`

## 1. Exact review identity

The reviewed object is the complete generated bundle. Certify the exact `SHA256SUMS` bytes and separately record its SHA-256. No artifact may be regenerated, reformatted, or copied through a newline-changing tool after certification.

The annotated-tag message is the exact bytes of `release-authority-v1.txt`. Its `review-set-sha256` binds the plan, evidence manifest, changelog input, Release body, and both asset ledgers without a circular self-hash. The candidate tree must contain every bundle file at `docs/releases/v0.52.0/` before tagging.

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

- `docs/releases/v0.52.0/CHANGELOG.release.md`
- `docs/releases/v0.52.0/candidate-assets.v1.json`
- `docs/releases/v0.52.0/input-manifest.v1.json`
- `docs/releases/v0.52.0/predecessor-assets.v1.json`
- `docs/releases/v0.52.0/release-authority-v1.txt`
- `docs/releases/v0.52.0/release-body.md`
- `docs/releases/v0.52.0/release-plan.md`
- `docs/releases/v0.52.0/SHA256SUMS`

The hardening allowlist is closed at the release workflow plus these evidence paths. No release-hardening plan file is part of the contract: AgentsCommander issue #2183 removed `plans/` from the repository and dropped the derived plan route with it. Any implementation record is governance content kept outside the repository, and this bundle never hashes or incorporates it.

## 2. Frozen read-only facts

- Git remote main and GitHub API agree at `0ced1aab9e7786761e00d1ee1aeb2235d85d0ac3`.
- Ordered planning-base parents: [181db18d1845504fb8a9ecfd69b41d582802ca83, 16d3f7c680c5b4bf4ff9fe434a41d2bfb3c4af56].
- Base `.github/workflows/release.yml` blob: `8847acc3c1216b8aa2cd975e7521a4f77b7f621b`; content SHA-256: `2958698b5b88f4b1610d7a39026aeda87c25c6cea3fe95e135507324c8bf0ef1`.
- Predecessor annotated object: `5f0adcc4602d7d6b7e1c88abeef2532d1d043b2a`; peeled commit: `30eedb42fc8634e0833952c2dcb9091891fc3940`.
- Predecessor immutable GitHub Release id: `483910209`.
- npm latest: `0.51.0`; candidate tag, Release, and npm version are absent at both discovery snapshots.
- Ruleset/reviewer authority: rules require approval; `mblua` has the documented admin exception only for unavailable self-review after every check passes.
- Tag immutability/binding policy: the repository lacks a selected tag-protection guarantee, so every job/rerun and final verifier fail on any object/peeled movement.
- Release asset upload design: direct uploader jobs receive job-local contents: write and no id-token.
- Frozen GitHub CLI: `gh 2.108.0`, archive `gh_2.108.0_linux_amd64.tar.gz`, SHA-256 `09e70fd99387e52be0194131aafbac111d3404970ccc0a936f77654bba5f691e`.

Resolved action pins:

- `actions/checkout@fbc6f3992d24b796d5a048ff273f7fcc4a7b6c09` (discovered from `fbc6f3992d24b796d5a048ff273f7fcc4a7b6c09`)
- `actions/setup-node@a0853c24544627f65ddf259abe73b1d18a591444` (discovered from `a0853c24544627f65ddf259abe73b1d18a591444`)
- `actions/upload-artifact@043fb46d1a93c77aae656e7c1c64a875d1fc6a0a` (discovered from `043fb46d1a93c77aae656e7c1c64a875d1fc6a0a`)
- `dtolnay/rust-toolchain@4360b52568e2003a75bf9bc1d59f33a8e3fc893c` (discovered from `4360b52568e2003a75bf9bc1d59f33a8e3fc893c`)
- `swatinem/rust-cache@6323deb102c322ba6fcbdcafc7e3dddab59af2b6` (discovered from `6323deb102c322ba6fcbdcafc7e3dddab59af2b6`)
- `tauri-apps/tauri-action@84b9d35b5fc46c1e45415bdb6144030364f7ebc5` (discovered from `84b9d35b5fc46c1e45415bdb6144030364f7ebc5`)

Current version surfaces to advance with the repository's version tool:

- `package.json` `/version`: `0.52.0` (blob `e127304b506a6c5edd48afa9843d5619b82c94c1`)
- `package-lock.json` `/version`: `0.52.0` (blob `dde119aadc7b98a476d0af5f7bcc582a49d111ad`)
- `package-lock.json` `/packages//version`: `0.52.0` (blob `dde119aadc7b98a476d0af5f7bcc582a49d111ad`)
- `npm/package.json` `/version`: `0.52.0` (blob `e5673ff6ca8cf9bf85b822379655e2b33be3199b`)
- `npm/install.js` `const VERSION`: `0.52.0` (blob `db86007f3a1092cc0247a5fcff805b909693110b`)
- `src-tauri/Cargo.toml` `[package].version`: `0.52.0` (blob `3dba91d233a9f9100ec4c9f3ea49f0f5935a8951`)
- `Cargo.lock` `agentscommander.version`: `0.52.0` (blob `0b53e5fb24df5b5589be80dd8406e40d6774e860`)
- `src-tauri/tauri.conf.json` `/version`: `0.52.0` (blob `ed2d374826aaa57ac679cf057164706ecc586624`)

Approved scope:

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

Before implementation, independently query remote main through raw Git and the GitHub ref API. Both must equal `0ced1aab9e7786761e00d1ee1aeb2235d85d0ac3`; the GitHub commit API must return the ordered parent list [181db18d1845504fb8a9ecfd69b41d582802ca83, 16d3f7c680c5b4bf4ff9fe434a41d2bfb3c4af56]; the contents API must return workflow blob `8847acc3c1216b8aa2cd975e7521a4f77b7f621b`. Any mismatch is `FROZEN_INPUT_CHANGED`: discard the bundle and run the generator again from a new config/output path.

This gate is not reused after required merges. Later gates bind `FINAL_CANDIDATE_MAIN` instead.

## 5. Hardening PR contract

Branch from the exact planning base. The exact changed-path allowlist is:

```text
.github/workflows/release.yml
docs/releases/v0.52.0/CHANGELOG.release.md
docs/releases/v0.52.0/candidate-assets.v1.json
docs/releases/v0.52.0/input-manifest.v1.json
docs/releases/v0.52.0/predecessor-assets.v1.json
docs/releases/v0.52.0/release-authority-v1.txt
docs/releases/v0.52.0/release-body.md
docs/releases/v0.52.0/release-plan.md
docs/releases/v0.52.0/SHA256SUMS
```

The allowlist is closed: no wildcard and no other changed path is permitted. Its final entry is the canonical plan path derived solely from the release issue number and candidate version; it is not a bundle artifact. The bundle files must be copied byte-for-byte from the reviewed output and verified against `SHA256SUMS` on the PR head. The workflow implementation must be generic for every normal `vX.Y.Z`; candidate-specific values live only in `docs/releases/$TAG/`.

For the selected merge method, record `HARDENING_HEAD` only after exact-head review. After protected merge, require a two-parent merge commit and assert the ordered parent vector is exactly:

```text
[0ced1aab9e7786761e00d1ee1aeb2235d85d0ac3, HARDENING_HEAD]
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

Only `publish-npm` receives `id-token: write`; it receives `contents: read`, uses `actions/setup-node` at an immutable commit with `node-version: 26` and `registry-url: https://registry.npmjs.org`, installs exact npm `12.2.3`, asserts both versions, and publishes with provenance. It must fail if `NODE_AUTH_TOKEN`, `NPM_TOKEN`, or the legacy package token is present. No other job receives OIDC.

Jobs that run GitHub attestation verification receive `attestations: read` and explicit `GH_TOKEN: ${{ github.token }}`. Before either attestation path, download only `gh_2.108.0_linux_amd64.tar.gz`, verify SHA-256 `09e70fd99387e52be0194131aafbac111d3404970ccc0a936f77654bba5f691e`, install from that verified archive, and require `gh version 2.108.0` before use.

Each macOS architecture is built once. The raw binary, app archive, and installer for that architecture must derive from that one build and one recorded digest manifest; no second macOS build may generate a competing asset.

Derive the immediate predecessor dynamically by strict normal-SemVer comparison, then require its exact annotated object, peeled commit, immutable public Release, and asset ledger. Do not use mutable `latest` alone as predecessor authority.

### Changelog and Release body

Replace the exact current `Unreleased` body once: remove it from `Unreleased` and insert it under `## 0.52.0`. The expected complete result is `CHANGELOG.release.md`; use `release-body.md` verbatim for the GitHub Release. Duplicate or residual copies fail.

Every version-side scope/changelog declaration below is mandatory; a missing scope issue, summary substring, changelog substring, or whole-word alternative fails closed:

- No release-specific scope/changelog semantic assertions are declared.

### Package and asset gates

Run the repository version tool for `0.52.0`; do not hand-edit version surfaces. Require all eight parsed surfaces to equal the candidate on the version PR head. Run `npm pack --dry-run`, create the tarball, inspect it, and smoke-install from that exact tarball before tagging.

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

After explicit authorization, create one annotated tag at `FINAL_CANDIDATE_MAIN` using the exact `docs/releases/v0.52.0/release-authority-v1.txt` bytes. Before push, require the local tag object type to be `tag`, its payload to match byte-for-byte, and its peeled commit to equal `FINAL_CANDIDATE_MAIN`.

After push, resolve the two remote records and execute exact assertions against the local annotated object and peeled commit. Do not merely display them. A missing record, extra record, changed object, or changed peeled commit stops all later claims.

The tag workflow then applies the every-job bootstrap, reuses only the exact draft for the exact tag on rerun, uploads/verifies the exact ledger, makes the Release immutable and public before npm, publishes npm once with provenance, and performs a clean install from the registry.

## 9. Recovery and completion

- Before GitHub publication, a failed run may resume only with the exact same annotated-object/peeled pair, payload, final candidate, draft id, and asset digests.
- After an immutable public Release exists, never delete, replace, or recreate it. If npm is absent, resume only the npm job from the exact verified Release and package tarball.
- If npm already contains the version, require exact repository/tag/provenance/tarball identity; otherwise stop for a new version.
- Never use `--clobber` to hide a digest mismatch. Idempotent overwrite is allowed only when the existing asset already belongs to the same guarded draft and the replacement digest is the exact expected digest.

Completion requires all 17 candidate assets and checksums, a public immutable GitHub Release, verified attestations, npm dist-tag/version/provenance/signature, clean npm install, and the destination executable reporting `0.52.0`. WG23 independently repeats GitHub/npm/executable verification before declaring the release complete.

## 10. Required negative suite

The workflow and preparation generator must reject: event SHA equated to tag object; missing candidate-tree evidence; a missing, changed, wildcarded, duplicated, or extra canonical-plan allowlist route; canonical-plan entry into `review-set-v1`, `SHA256SUMS`, or the bundle archive; a caller-supplied canonical-plan config key; reordered/duplicated execution; stale planning-base final gate; ancestry-only topology; absent/moved/lightweight/duplicate tag records; post-tag absence semantics; insufficient uploader permission or excess OIDC; duplicated/weakened changelog; mutable/mismatched GitHub CLI; missing npm registry/version/token gates; unsatisfied reviewer authority; malformed manifests/payloads; changed main; candidate collisions; ambiguous GitHub/npm errors; duplicate/missing/extra assets or facts; path traversal; output escape; caller-controlled CLI fixture injection; credential material in any input/evidence/error/artifact; and wrong `review-set-v1` order, byte, separator, terminator, or length-prefix semantics.
