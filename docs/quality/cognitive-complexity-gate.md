# Cognitive complexity gate

AgentsCommander caps a function's cognitive complexity at **25**. Every pull request is measured
by Clippy on Windows and Linux, and on macOS as well when the run is a full-tier run (section 6);
the measured sites are checked against a committed baseline.
This page says what the gate reports, which results can fail a CI job, how to fix a finding, and
exactly what the measurement cannot see.

The gate has two parts:

- `test-debt` runs the suppression scan and the baseline ratchet through
  `scripts/check-cognitive-complexity.mjs`.
- each of the three Rust legs - `rust-regression-windows` (Windows), `clippy-linux` (Linux) and
  `rust-regression-macos` - runs

  ```bash
  cargo clippy --locked --workspace --all-targets --message-format=json \
    -- -D warnings --force-warn clippy::cognitive_complexity
  ```

  and hands the JSON capture to the same script. `test-debt`, the Windows leg and the Linux leg run on
  every pull request event; the macOS leg runs only in the full tier (section 6).

The threshold comes from the root `clippy.toml`, pinned there so a future change of Clippy's
default cannot move the gate:

```toml
cognitive-complexity-threshold = 25
```

`--force-warn` makes the cognitive lint report without failing the build for it, and no lint
attribute can silence it. The baseline, `cognitive-complexity.baseline.json`, records the sites
that were already above 25 when the gate was adopted; it is JSON, so it cannot carry a comment
and this page is linked from `clippy.toml` instead.

## 1. What the gate reports, and how to fix it

Every site that Clippy reports above 25 is either **NEW** (not in the baseline) or **STALE** (in
the baseline but no longer observed). Either one, unless accepted, makes the check exit nonzero and
must be fixed. On a Rust leg, the step is marked failed but has `continue-on-error`, so the job can
stay green if nothing else fails (see the exit codes below). A NEW finding prints the Clippy
diagnostic first and then a line like the first one below; a STALE finding prints only its line,
because Clippy no longer reports that site:

```text
NEW cognitive complexity above 25: rust:src-tauri/src/agent_update.rs::impl:TargetProcessOwner::settle#a3d53f9cd47b (observed 1, baseline absent) on windows
STALE baseline entry: rust:src-tauri/src/agent_update.rs::impl:TargetProcessOwner::settle#a3d53f9cd47b (baseline 1, observed none) on windows
```

Both lines sample the message format, not a real gate run: the id and anchor name a real baselined
site, and only the parenthesised state is illustrative.

### NEW: a function that was not baselined

Fix it by **bringing the function to 25 or below**. No attribute will help:
`#[allow(clippy::cognitive_complexity)]` and `#[expect(...)]` cannot lower a force-warned lint,
and simply writing either of the spellings `cognitive_complexity` or `cognitive-complexity` in any
`.rs` file makes `npm run cog:scan` exit nonzero (rule S1), even with no other finding; the end of
this section says what that does in CI. Regenerating the baseline does not
legitimise the new debt: the baseline may only shrink, and its rules are in section 3.

### STALE: a baselined entry that no longer matches

The usual cause is that the debt is gone. Then **delete or shrink the entry in the same pull
request that fixed the debt**, so the shrink is accepted (section 3). The other cause is that the
site's header text changed - a rename, a move, or a signature edit - which moves its site anchor
without anyone touching the complexity. There is no re-anchoring path for that; the way out is
again to reduce the function to 25 or below, so there is no debt left to re-anchor, and remove the
entry in the same pull request. Section 4 lists the edits that bounce this way.

### STALE allowlist entry: an exemption that matches nothing (#4166)

A `cog` entry of `sanitizing.allowlist.json` that accepts no NEW or STALE finding prints
`STALE allowlist entry: ... matches no finding on <platform>`. Remove the entry in the same pull
request. This is the one checker exit code in the table below that **fails the leg**. The
Complexity check step itself has `continue-on-error`, so with NEW or STALE baseline findings alone
the step is marked failed but the job can stay green if nothing else fails. They must still be
fixed. The `Stale allowlist enforcement` step after it fails the leg in this case, and when there
is no valid exit code (explained below the table). The other gates'
stale allowlist entries still only warn.

The exit codes of the Complexity check (the checker's `--capture` mode) are a contract with that
step and with the Rust checks of `npm run ci:local`. This table does not cover the `test-debt`
commands, which are described at the end of this section:

| Exit | Meaning | CI and `ci:local` |
|---:|---|---|
| 0 | no finding, or `--report` mode | pass |
| 1 | NEW or STALE baseline finding, or a capture/config failure | advisory (WARN) |
| 2 | usage error | advisory (WARN) |
| 3 | at least one unused `cog` allowlist entry, even alongside other findings | **fail** |

If the Complexity check ran but recorded no valid exit code, the enforcement step fails with a
transport diagnostic instead of assuming the allowlist is clean. A skipped or cancelled Complexity
check is not enforced. macOS runs only on the full tier, so its allowlist state is enforced only
when that leg runs.

To reproduce a failure locally:

```bash
npm run cog:self                                    # the detector's own tests
npm run cog:scan                                    # suppression scan, rules S1-S4
npm run cog:baseline -- --base-ref origin/main      # the baseline ratchet
```

The `test-debt` job runs these three commands in two steps: `cog:self` and then `cog:scan` in one,
and `cog:baseline` in the other. If a command exits nonzero, its step is marked failed, but both
steps have `continue-on-error`, so the job can stay green if nothing else fails. If `cog:self`
fails, `cog:scan` does not run in that step. Check the results and logs of the steps, not only the
job's. `npm run ci:local` runs the three commands separately and fails if any of them exits nonzero.
Every failure must still be fixed, even when the job is green.

## 2. What Clippy does not measure

The limits below are limits of the tool, measured at the pinned toolchain **rustc/Clippy
1.98.1**, not gaps this repository chose to leave. No other analyser is provided: a form listed
here is not measured by any part of the gate, and covering it would mean adding a different tool,
not changing this configuration.

### 2.1 Bodies produced by a `macro_rules!` expansion

Clippy does not report a body that an expansion produced. The qualifier is narrow, and the test is
the **origin of the item, not of the body text**:

- A **pass-through** macro - a `macro_rules!` or an attribute proc-macro that re-emits the item it
  received - **does** report normally. `pass!(fn pt() { ... })`, where the whole item is written
  at the call site and re-emitted, **is** reported.
- A macro that synthesises the item is **not** reported:

  ```rust
  macro_rules! make { ($name:ident, $body:block) => { fn $name() $body } }
  make!(f, { /* body written at the call site */ });
  ```

  is not reported even though the body came from the call site, because the `fn` item itself is
  synthesised by the expansion. A macro that generates the body outright is not reported either.

"The body was written by a human at the call site" is **not** the test, and saying so would
overstate the coverage.

### 2.2 `async` blocks and the tokio entry-point macros

Clippy does not report these forms, whatever their complexity:

- `let f = async move { ... };`
- an `async move { ... }` block inside an `async fn`; both this and the previous form emit nothing
  even at complexity 31;
- `#[tokio::test] async fn`;
- `#[tokio::main] async fn`.

An ordinary `pub async fn` **is** reported, and so is an ordinary `#[test] fn`.

The lexical weight of the excluded forms at adoption, counted with `ripgrep` over `src-tauri` and
`crates` and reported as occurrences, **not** as violations. They were measured on
`28e2180a94ee6d6da93b7f4ad0c0ebd076309471`, the phase 7 merge that adopted the gate; the counts
move with every pull request, so they are a snapshot of that commit, not a property the gate
maintains:

```bash
rg -o '#\[tokio::test' src-tauri crates | wc -l     # 1047
rg -o '#\[test\b' src-tauri crates | wc -l          # 4418
rg -o 'async move \{' src-tauri crates | wc -l      # 503
rg -o 'async \{' src-tauri crates | wc -l           # 140
rg -o '#\[tokio::main' src-tauri crates | wc -l     # 2
```

Nobody has measured how many of those occurrences would exceed 25; they are counts of text.

### 2.3 Code the platform does not compile

Clippy only measures code that the leg compiles, so `cfg`-excluded code is invisible on the
platform that excludes it. Every leg measures the whole workspace and all targets (section 6), so
in a full-tier run the residual here is code excluded on all three platforms at once. In a
light-tier run only Windows and Linux measure, so code that both of them exclude is not measured
by that run;
section 6.2 says what that means for a pull request.

## 3. The baseline may only shrink

`cognitive-complexity.baseline.json` records accepted debt; it may not grow. Only a toolchain refresh may exempt growth; a named historical cleanup below
allows a bounded shrink. Unless stated otherwise, the results below are those of the
`cog:baseline` command; the end of section 1 says what a failure does in CI and in `npm run ci:local`.

- **An addition makes `cog:baseline` exit nonzero.** Any anchor in the head baseline that was
  not in the base prints
  `Baseline grew without a toolchain refresh: <id>#<anchor> (<platform>)` followed by
  `The baseline may only shrink. Regenerating it does not legitimise new debt.`
- **A shrink must be earned.** Removing an entry is accepted only when the pull request touched
  the entry's `.rs` file (it appears in `git diff --name-only <base>...HEAD`) or the file is gone
  from the working tree. The id names the file that declares the module, so when its `mod:x`
  segments resolve to out-of-line module files (`mod x;` loading `x.rs`, `x/mod.rs` or a
  `#[path]` file), touching the resolved file or any module file it loads, recursively, also
  counts (#3965). Otherwise the step prints
  `Baseline entry removed without touching its file: <id>#<anchor> (<platform>)` followed by
  `A shrink is only credible where the pull request changed the code. Include that file, or explain the removal in a toolchain-refresh pull request.`
- **The single growth exemption is a toolchain refresh.** If the diff contains **no `.rs` path** and the
  head baseline's `toolchain` is **strictly higher** than the base's (numeric comparison of the
  dotted components, left to right), additions are accepted and the step prints
  `TOOLCHAIN REFRESH: <base> -> <head> (<n> additions, <m> removals)`. The reason is that a
  higher Clippy can measure more, so
  the recorded set legitimately grows with it - and only then may the baseline grow.
- **A downgrade does not qualify.** An equal or lower version is not a refresh: the exemption
  exists for a *stricter* measurement, and a lower toolchain is a weaker one, so growth under it
  would bless new debt with an older tool rather than account for new rules. In practice the run
  toolchain must also equal the baseline's `toolchain` field, so lowering the pin without editing
  the baseline makes the Complexity check exit nonzero with `baseline toolchain must be ...`;
  editing it does not make the diff exempt, because the direction test still rejects it.

### Historical shrink #3319

Only the three Windows/Linux/macOS occurrences of
`rust:src-tauri/src/phone/mailbox/self_switch.rs::impl:MailboxPoller::resolve_repo_path`
with anchor `81f48c31ba89` may be removed together without touching their source.
The base baseline Git blob must be `461937d898eaa388f0e4bb102d479be1fe462e87`,
both toolchains must be `1.98.1`, and no addition or replacement is allowed.
Base and HEAD source blobs and the attribute-aware working-tree Git hash must all equal
`735d686ea90efeb7248ed2b07ad4b7adadd24cc6`; the source must be untouched in the real diff.
Missing files, read/Git errors and mismatches never grant this exemption. Other removals still
need the ordinary touched/gone proof. The checker prints each historical-cleanup tuple.
Once the entry leaves the comparison base the exception is dormant; do not replay an artificial
base, reintroduce debt, or change the pins to accommodate drift. A returning warning is NEW.

## 4. Renames, moves and header edits bounce by design

The baseline matches **sites**, not names. These edits change the id or the site anchor of a
baselined site, so the old entry becomes STALE and the new one is NEW - one of each, and the gate
asks for a fix:

- renaming the function, or any scope in its container path;
- moving it to another file;
- moving it between two `impl` blocks, or in or out of a `trait`;
- editing its signature;
- editing a closure's parameter list.

There is no automatic re-anchoring. The remedy is section 1: reduce the function to 25 or below
and remove the entry in the same pull request that touched the file. The precisely pinned
historical #3319 cleanup in section 3 also permits its three recorded removals.

Growth is deliberately different: a baselined function may keep growing **in its body**, at any
complexity, without bouncing. The anchor is computed from the site's header text and stops at the
body brace, so accepted debt stays accepted while it is being paid down (or not). Section 5.5
gives the same story for whitespace.

## 5. Identity: the id, the container and the site anchor

### 5.1 The id shape

Every measured site gets a stable id:

```text
rust:<file>::<container>::<name>
```

- `<file>` is the repository-relative POSIX path of the source file.
- `<container>` is the `::`-joined path of the scopes that **really enclose** the site, outermost
  first: `mod:<name>`, `trait:<name>`, `fn:<name>`, and `impl:<header>`. The `impl` token is the
  normalised `impl` header - trait, generics, bounds and lifetimes all included, with a trailing
  `where ...` clause removed. It is what tells `impl A` and `impl B` apart, and `impl Display for
  F` from `impl Debug for F`. Nothing is cut at `<`.
- `<name>` is the function or method name; a closure is `{closure}`.

A closure inside `run` in `src-tauri/src/lib.rs` therefore ids as:

```text
rust:src-tauri/src/lib.rs::fn:run::{closure}
```

### 5.2 The site anchor

An id names a bucket; the **site anchor** names one site inside it. The anchor is the first 12
lowercase hex characters of the SHA-256 of the site's own header text: the text from the site's
position to the `{` that opens its body, with whitespace runs collapsed to one space and comments
and strings contributing nothing. The **body is not in it** - that is what lets a baselined
function grow (section 4). A signature edit **does** move it.

The baseline stores, for each id, the sorted list of anchors observed per platform; a platform that
observed no site of an id has no entry for it there. For example:

```json
{
  "id": "rust:src-tauri/src/agent_update.rs::impl:TargetProcessOwner::settle",
  "sites": {
    "windows": ["a3d53f9cd47b"],
    "linux": ["a3d53f9cd47b"],
    "macos": ["a3d53f9cd47b"]
  }
}
```

Comparing anchors as a multiset, not by count, is what closes R-C1: replacing one site with
another inside one id is one STALE plus one NEW, and the ratchet refuses the addition.

### 5.3 R-C1 is closed; R-C1' is the one open limitation

- **R-C1 is closed.** Fixing one site and adding another above 25 in the same function is one
  STALE plus one NEW, and the check exits nonzero unless both are accepted.
- **R-C1' is open and declared.** Two sites of one id whose header text is byte-identical after
  whitespace collapsing share one anchor, so a swap between them is invisible to the ratchet. The
  shape a reader will actually meet is **two bare `|| {` closures in one function**: a closure's
  span starts at the `|`, so `move` sits outside the text and every parameterless closure of that
  function carries the same header text. The same holds for a repeated parameter name:
  `|_| {` or `|e| {`, repeated in one function, collides with itself. The typed
  `|x: u32|` example is not the common case.
  The prevalence is **unmeasured**: nobody has counted how many multi-closure ids hold two
  byte-identical headers, so no rate is quoted here. The price of this design is stated in section
  4: editing a signature or a closure's parameter list on baselined debt now bounces.

### 5.4 Two items sharing one id across `cfg`

Two items that share a path under mutually exclusive `cfg` attributes share an id. The
per-platform anchor arrays keep them apart, because each platform compiles only its own site.
The exception is a `#[cfg(test)]` and `#[cfg(not(test))]` pair: both compile on one platform
under `--all-targets`, so that id holds two sites there. When their headers read the same, the two
sites also share one anchor - an instance of R-C1' above.

### 5.5 `impl` headers and site headers are whitespace-sensitive

Editing an `impl` header renames **every** id inside the block, so it bounces like a rename
(section 4). The normalisation collapses whitespace runs but does **not** remove a trailing comma,
so a multi-line generic list

```rust
impl<
  A,
  B,
> Foo<A, B> { ... }
```

normalises to `< A, B, > Foo<A, B>` while the one-line spelling `impl<A, B> Foo<A, B> { ... }`
gives `<A, B> Foo<A, B>`. Reformatting such a header therefore renames every id in the block with
no change of meaning.

The site anchor normalises the same way: `f(a: u32) {` and a multi-line header with `a: u32,`
before `) {` give different anchors, so reflowing a baselined site's own header bounces it exactly
as an edit would.

No case pins CRLF against LF, and none needs to: each platform captures and compares against its
own checkout, so a line ending never crosses between the two sides of a comparison.

## 6. Coverage: three platforms, the whole workspace, two tiers

### 6.1 Which leg runs when

All three Rust legs run the same command over `--workspace --all-targets`, so in a run where a leg
runs, a function above 25 is measured on that platform wherever it compiles, tests and benches
included, and macOS is no longer narrower than Windows and Linux.

Not every run has all three legs. `.github/workflows/pr-regression-gates.yml` splits its jobs into
two tiers, decided by its `ci-tier` job:

- **Light tier, on every event:** `test-debt` (suppression scan and baseline ratchet),
  `rust-regression-windows` (Windows leg), `clippy-linux` (Linux leg), `rust-fmt`,
  `rust-slow-test-windows`, `issue-1850-release-windows` (no clippy, so no leg),
  and `frontend-regression`.
- **Full tier, only when `ci-tier` sets `full=true`:** everything else, including
  `rust-regression-macos` (macOS leg). `rust-regression-linux` is also full-tier only, but it no
  longer carries the gate; the Linux leg is `clippy-linux`.

`ci-tier` sets `full=true` when any of these holds:

- the run was started by `workflow_dispatch`;
- the run was started by adding the `ci:full` label (the workflow also triggers on `labeled`).
  The label is one-shot: later pushes run the light tier even while it stays on, so to get a full
  run on a newer head, remove the label and add it again;
- the workflow's `github.run_number` is a multiple of 10. The counter is shared by every run of
  this workflow in the repository, so it is roughly one run in ten, not one pull request in ten,
  and nobody chooses which.

So on every pull request the Windows leg, the Linux leg and the baseline ratchet run, and the
macOS leg runs only in full-tier runs. Section 1 says which results can fail a job. macOS
stays in the full tier because the Linux runner
cannot stand in for it: in #2424, `cargo clippy --target aarch64-apple-darwin` on ubuntu failed
with exit 101, since `objc2-exception-helper` compiles C for Darwin and needs the Apple SDK.

### 6.2 A macOS-only finding can surface on someone else's pull request

A site that only macOS compiles - typically code under a `cfg` for that platform - is not measured
by a light-tier run. A pull request that adds such a site above 25, or that fixes or moves a
baselined site only macOS observes without removing its entry, can therefore pass its light-tier
checks and be merged. The finding then appears as `NEW ... on macos` or `STALE ... on macos` in the
next full-tier run of **any** pull request based on that main, which may not have caused it.

If that happens to your pull request:

1. Reproduce the finding against your pull request's base, on the same platform, with the same
   toolchain and the same configuration (features and `cfg`). Not touching the reported file does
   not prove the cause is in main: a change to a parent module's `cfg` or to the features in a
   `Cargo.toml` can make functions of an untouched file appear or disappear. Only if the base shows
   the same finding did it come from main.
2. Do not grow the baseline to get past it: section 3 does not allow the addition, and
   `cog:baseline` exits nonzero. A
   `STALE` entry can be removed only where section 3 accepts the shrink: the pull request touched
   the entry's `.rs` file, that file is gone, or the exact historical #3319 cleanup applies.
   So if main deleted the file
   and left its entry behind, any pull request, yours included, may remove the entry.
3. Otherwise fix it at the source: a separate pull request that brings the function to 25 or below
   (for `NEW`), or that removes the entry under the same rule (for `STALE`), labelled `ci:full` so
   its macOS leg runs. Once it merges, merge main into your pull request and rerun.

To avoid causing this, add the `ci:full` label **after the last push, before merging** any pull
request that changes code under a macOS-only `cfg`, or that edits or removes baseline entries whose
sites only macOS observes (if the label is already on, remove it and add it again). That run checks
the final head on all three legs.

### 6.3 One invocation on macOS

macOS carries one invocation, not two: the workspace measured clean under `-D warnings` there, so
enforcement and measurement share a single compile. The alternative shape - keeping the enforcing
invocation on `src-tauri` only and adding a second, measurement-only invocation over the whole
workspace - would cost **one extra macOS compile per full-tier run**. It is not in use.

Because a leg sees only what it compiles, the residual scope of a full-tier run is the code
excluded on all three platforms at once (section 2.3).

## 7. Bumping the pinned Rust version

The pin is one Rust version written in many places. A bump changes every active place below
in one pull request. A pull request that changes only some of them, an automated update
included, is incomplete.

Active places (change them to the new version):

- the root `rust-toolchain.toml` (`channel`). Rustup reads it for every ordinary `cargo` or
  `rustc` call whose working directory is inside the repo, so local development and every
  workflow job without its own `toolchain:` input use the pinned version;
- `.github/workflows/`: `toolchain:` inputs, run-time checks that compare `rustc -vV` with it,
  `--rustc-version` arguments, step names, comments;
- validators: `scripts/check-too-many-lines.mjs`, `scripts/check-clippy-seven.mjs` and the
  `TOOLCHAIN` constant in `scripts/check-struct-excessive-bools.mjs`;
- the `toolchain` field of `too-many-lines.baseline.json`, `clippy-seven.baseline.json`,
  `struct-excessive-bools.baseline.json` and `cognitive-complexity.baseline.json`; regenerate
  each baseline from emissions made with the new version, never edit only the field;
- tests: `scripts/check-too-many-lines.test.mjs` and `scripts/check-clippy-seven.test.mjs`
  (`scripts/check-struct-excessive-bools.test.mjs` reads the `TOOLCHAIN` constant);
- gate docs: `docs/quality/too-many-lines-gate.md`, `docs/quality/clippy-seven-gate.md` and
  section 2 of this file.

Historical places (keep the old version, do not change):

- the #3319 and #3527 shrink clauses in `scripts/check-cognitive-complexity.mjs`, which admit
  only baselines whose two toolchains are that old version, and the self-tests in that file that
  build their fixtures;
- section 3 (#3319) and section 8 of this file.

`cargo +<toolchain>`, `RUSTUP_TOOLCHAIN` and a `rustup override` on a closer directory still
beat the file. Do not add a second toolchain file or remove the root one.

To bump:

1. List every candidate with `git grep -n -F '<old version>'` over the whole repository. Change
   each hit in an active place; leave each hit in a historical place. Run the grep again: only
   historical hits may remain. Do not trust a fixed count; the grep is the list and this section
   says which hits are historical. A hit in a file not named here: STOP and classify it before the
   bump. Why all active places: rustup prefers the file over the version a workflow installs as
   default, so a stale `toolchain:` input can pass silently, while a stale run-time check fails
   the job (`toolchain pin did not take effect` or a failed `test`), a stale validator rejects
   the regenerated baselines, and a stale `--rustc-version` argument mislabels the data.
2. Regenerate the baseline from the three platforms' emissions, merged by the script's `--merge`
   (it refuses unless all three agree on commit and rustc version). A light-tier run produces the
   Windows and Linux emissions but not macOS, so label the pull request `ci:full` to get all three. The toolchain-refresh
   exemption of section 3 accepts the resulting additions.
3. Touch no `.rs` file in that pull request. The exemption requires a diff with no `.rs` path;
   that is what keeps a toolchain bump from smuggling source changes.
4. When the new toolchain's lints demand `.rs` changes, split them into their own, earlier pull
   request. The pin and the regenerated baseline follow in the second one.


## 8. One-time historical cleanup #3527

Delegated decisions P339-1/P340-1 in
[the issue](https://github.com/mblua/AgentsCommander/issues/3527#issuecomment-6570315755)
authorize a separate historical shrink clause and growth of the existing checker without
splitting it. This narrowly replaces the earlier prohibition on new historical exceptions;
it does not authorize new debt or change threshold 25, Clippy 1.98.1 or the allowlist.

The checker freezes 18 exact identities, their 54 singleton platform/anchor tuples and
17 source Git blobs. Admission requires no additions, both baseline toolchains literally
1.98.1, precisely those selected sites in the base, no selected identity in the head and
complete removals equal to those 54 tuples. No partial or extra shrink qualifies.
Top-level metadata and the non-sites fields of every common nonselected entry must have
identical key sets and recursively equal values. Object key order is ignored; array order
and missing versus present keys matter. Selected-entry presence/sites and all removals
are checked separately, not hidden by metadata comparison.

The base baseline Git blob must be 775da4366730fe0e1e5a3d3262e1e038a0441ac5.
Each pinned source must be untouched in the committed diff and readable in the workspace;
its base, HEAD and attribute-aware workspace Git hashes must equal the frozen source pin.
The workspace check uses Git hash-object --path, preserving Git's CRLF normalization.
Missing evidence, IO/Git/hash failure or any mismatch denies historical admission.
Ordinary touched/gone proof and the earlier #3319 clause remain independent. Schema errors,
growth rejection and higher-toolchain/no-Rust refresh retain their existing behavior.

An accepted cleanup prints exactly 54 historical-cleanup#3527 records with identity,
anchor and platform, alongside accepted-removal records. Blocked removals likewise report
all three fields. Self-tests exercise real dispatch, per-path pins and guard mutations.
Native Windows, Linux and macOS captures must independently prove zero NEW, STALE baseline
and STALE allowlist findings; self-tests alone do not establish native absence.

After the base no longer contains these identities, the clause is dormant. Never repin it,
replay an artificial base or reintroduce removed debt. A returning warning is NEW.
