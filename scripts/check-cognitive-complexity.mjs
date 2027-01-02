#!/usr/bin/env node
/**
 * (phase 1) - cognitive-complexity gate skeleton and scan.
 *
 * `--scan-sources` is pure text over files and needs no Rust toolchain:
 *
 * - S1 fails on `cognitive_complexity` / `cognitive-complexity` in any `*.rs`,
 *   closing the per-function threshold attribute and every allow/expect
 *   spelling that names the lint.
 * - S2 lexes Rust attributes and fails on a `clippy` cfg identifier token in a
 *   `cfg` / `cfg_attr` attribute, including nested predicates, raw identifiers,
 *   comments and trailing commas. Strings and comments are opaque. It fails
 *   closed on an unterminated attribute/comment or an unsupported token inside
 *   a cfg predicate.
 * - S3 fails on any `clippy.toml` / `.clippy.toml` except a root `clippy.toml`
 *   whose only active line is the pinned `cognitive-complexity-threshold = 25`
 *   assignment (blank lines and whole-line `#` comments allowed).
 * - S4 is a byte allowlist for Cargo configs: the sole root
 *   `.cargo/config.toml` must hash to the recorded digest, and every other
 *   `.cargo/config(\.toml)?` path fails.
 *
 * The walker skips `target/`, `node_modules/`, `dist/` and `.git/`, and fails
 * on a symlink below its included tree so a linked Rust source cannot vanish
 * from the scan.
 *
 * The self-test runs entirely in memory through the same pure functions the
 * scan uses; every file, byte and environment read is injectable.
 *
 * (phase 3) - the capture pipeline and the verdict.
 *
 * `--capture` reads a `cargo clippy --message-format=json` stream, checks the
 * environment and the capture's integrity, asserts the threshold from both the
 * configuration and the data, normalises paths, collapses records to distinct
 * primary spans, rebuilds each site's id and anchor with phase 2's rule, and
 * compares the observed anchors against the baseline as multisets. `--report`
 * prints notices and returns 0; the enforcing mode prints `::error::`
 * annotations with a remedial line and returns 1. `--emit` writes the observed
 * anchors, and only after every check before the comparison has passed.
 *
 * (phase 4) - the baseline ratchet, the merge and the probe
 * classifier.
 *
 * `--baseline-diff` validates the head and base documents against phase 3's
 * schema, compares anchor multisets per `(id, platform)` so an equal-length
 * swap is one addition and one removal, exempts growth only for a strictly
 * higher toolchain with no `.rs` path in the diff, and accepts a removal only
 * when its file changed or is gone. `--merge` builds the baseline from exactly
 * three per-platform emissions that agree on commit and rustc version.
 * `--classify-probe` decides a probe capture's shape, integrity first. Every
 * PR runs `--baseline-diff` (`npm run cog:baseline`) against the committed
 * `cognitive-complexity.baseline.json`; no workflow or npm script calls
 * `--merge` or `--classify-probe`, so run them by hand.
 *
 * See docs/quality/cognitive-complexity-gate.md (added in phase 8).
 */

import { spawnSync } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { ALLOWLIST_FILE, parseAllowlist, isMain } from './sanitizing_baseline.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const SKIP_DIRS = new Set(['target', 'node_modules', 'dist', '.git']);
const PLATFORMS = new Set(['windows', 'linux', 'macos']);
const ROOT_CARGO_CONFIG = '.cargo/config.toml';
const ROOT_CARGO_CONFIG_SHA256 = 'a64c48300486b9bd06dd77b2ab72ebb53b18dc6a475be4546a26c8d9bb67963e';
const PINNED_THRESHOLD_LINE = 'cognitive-complexity-threshold = 25';
const CARGO_CONFIG_RE = /(^|\/)\.cargo\/config(\.toml)?$/;
const S1_RE = /cognitive_complexity|cognitive-complexity/g;

const USAGE = String.raw`Usage: node scripts/check-cognitive-complexity.mjs --self-test
       node scripts/check-cognitive-complexity.mjs --scan-sources
       node scripts/check-cognitive-complexity.mjs --capture <file> --clippy-exit <n> \
             --platform <platform> --rustc-version <v> [--report] [--emit <file>] \
             [--workspace-root <dir>] [--commit <sha>]
       node scripts/check-cognitive-complexity.mjs --baseline-diff --base-ref <ref>
       node scripts/check-cognitive-complexity.mjs --merge <emitted.json>... --out <baseline.json>
       node scripts/check-cognitive-complexity.mjs --classify-probe <file> --probe-exit <n>

Runs the in-memory self-test of the cognitive-complexity detector, scans the
repository for Clippy cognitive-complexity suppression routes (rules S1 to S4),
reads a Clippy JSON capture and applies the baseline ratchet, ratchets a
baseline against a base ref, merges the three platform emissions into one
baseline, or classifies a macOS -D warnings probe capture.

  --self-test         Run the in-memory self-test; touches no file.
  --scan-sources      Walk the repository (skipping target/, node_modules/,
                      dist/ and .git/) and fail on any S1-S4 hit.
  --capture <file>    Read the JSON capture and compare it to the baseline.
  --clippy-exit <n>   The exit code of the clippy run that produced <file>.
  --rustc-version <v> The rustc release the capture was produced with.
  --report            Print findings as notices and return 0; an absent
                      baseline is an empty baseline, and no error annotation is
                      ever emitted.
  --emit <file>       Write the observed anchors after a successful read.
  --workspace-root <dir> The root that relative file_name values are read
                      under; defaults to the repository root.
  --commit <sha>      The commit recorded in the --emit document.
  --platform <p>      Declare the platform: windows, linux or macos.
  --baseline-diff     Ratchet the head baseline against --base-ref: additions
                      fail and removals must touch their file or name one gone.
  --base-ref <ref>    The git ref --baseline-diff reads the baseline from.
  --merge             Build the baseline from exactly three --emit documents,
                      one per platform, agreeing on commit and rustcVersion.
  --out <file>        Where --merge writes the merged baseline.
  --classify-probe <file> Classify a probe capture: integrity, then the shape.
  --probe-exit <n>    The exit code of the probe run that produced <file>.
  --help              Print this usage and exit 0.

Exit codes: 0 pass (and always in --report mode), 1 a NEW or STALE baseline
finding or a capture/config failure, 2 a usage error, and 3 (#4166) when any
cog entry of sanitizing.allowlist.json matches no finding, even alongside
other findings. CI blocks only on 3.`;

export class UsageError extends Error {}

class RustSourceError extends Error {
  constructor(message, offset) {
    super(message);
    this.offset = offset;
  }
}

function compareLexically(a, b) {
  if (a < b) return -1;
  if (a > b) return 1;
  return 0;
}

function lineOf(source, index) {
  let line = 1;
  const limit = Math.min(index, source.length);
  for (let i = 0; i < limit; i += 1) {
    if (source.codePointAt(i) === 10) line += 1;
  }
  return line;
}

function isIdentStart(ch) {
  return ch !== undefined && ((ch >= 'a' && ch <= 'z') || (ch >= 'A' && ch <= 'Z') || ch === '_');
}

function isIdentContinue(ch) {
  return isIdentStart(ch) || (ch !== undefined && ch >= '0' && ch <= '9');
}

/** Returns the index after a char escape whose body starts at `j` (just past the `\\`):
 *  a `u{...}` escape or one escaped char. */
function escapedCharEnd(source, j) {
  if (source[j] === 'u' && source[j + 1] === '{') {
    j += 2;
    while (j < source.length && source[j] !== '}') j += 1;
    if (source[j] === '}') j += 1;
  } else if (j < source.length) {
    j += 1;
  }
  return j;
}

/**
 * A Rust tokenizer, just enough to walk attribute argument lists.
 *
 * Tokens are `{ type, value, start, end }`; `type` is one of `ident`,
 * `punct`, `string`, `number` or `other`. Comments and whitespace are skipped
 * (nested block comments included). Strings, raw strings, byte strings and
 * char literals are opaque. A raw identifier `r#name` is reported as the
 * identifier `name`. An unterminated comment or literal is a hard error.
 */
class RustTokenizer {
  offset = 0;

  constructor(source) {
    this.source = source;
  }

  error(message, offset = this.offset) {
    throw new RustSourceError(message, offset);
  }

  skipTrivia() {
    const source = this.source;
    for (;;) {
      const ch = source[this.offset];
      if (ch === undefined) return;
      if (ch === ' ' || ch === '\t' || ch === '\n' || ch === '\r') {
        this.offset += 1;
        continue;
      }
      if (ch === '/' && source[this.offset + 1] === '/') {
        this.offset += 2;
        while (this.offset < source.length && source[this.offset] !== '\n') this.offset += 1;
        continue;
      }
      if (ch === '/' && source[this.offset + 1] === '*') {
        this.skipBlockComment();
        continue;
      }
      return;
    }
  }

  skipBlockComment() {
    const source = this.source;
    const start = this.offset;
    let depth = 0;
    while (this.offset < source.length) {
      if (source[this.offset] === '/' && source[this.offset + 1] === '*') {
        depth += 1;
        this.offset += 2;
        continue;
      }
      if (source[this.offset] === '*' && source[this.offset + 1] === '/') {
        depth -= 1;
        this.offset += 2;
        if (depth === 0) return;
        continue;
      }
      this.offset += 1;
    }
    this.error('unterminated block comment', start);
  }

  readNormalString(quoteStart) {
    const source = this.source;
    let j = quoteStart + 1;
    while (j < source.length) {
      if (source[j] === '\\') {
        j += 2;
        continue;
      }
      if (source[j] === '"') {
        const end = j + 1;
        this.offset = end;
        return { type: 'string', value: source.slice(quoteStart, end), start: quoteStart, end };
      }
      j += 1;
    }
    this.error('unterminated string literal', quoteStart);
  }

  tryReadPrefixedString(start) {
    const source = this.source;
    let j = start;
    if (source[j] === 'b' || source[j] === 'c') {
      if (source[j + 1] === '"') return this.readNormalString(j + 1);
      if (source[j + 1] === 'r') j += 1;
      else return null;
    }
    if (source[j] !== 'r') return null;
    j += 1;
    let hashes = 0;
    while (source[j] === '#' && hashes < 255) {
      hashes += 1;
      j += 1;
    }
    if (source[j] !== '"') return null;
    const terminator = `"${'#'.repeat(hashes)}`;
    const close = source.indexOf(terminator, j + 1);
    if (close === -1) this.error('unterminated raw string literal', start);
    const end = close + terminator.length;
    this.offset = end;
    return { type: 'string', value: source.slice(start, end), start, end };
  }

  readCharOrLifetime(start) {
    const source = this.source;
    let j = start + 1;
    if (source[j] === '\\') {
      j = escapedCharEnd(source, j + 1);
      if (source[j] === "'") {
        this.offset = j + 1;
        return { type: 'string', value: source.slice(start, j + 1), start, end: j + 1 };
      }
    } else if (source[j] !== "'" && source[j + 1] === "'") {
      this.offset = start + 3;
      return { type: 'string', value: source.slice(start, start + 3), start, end: start + 3 };
    }
    return this.readLifetimeOrIdent(start, j);
  }

  readLifetimeOrIdent(start, j) {
    const source = this.source;
    if (isIdentStart(source[j])) {
      let k = j;
      while (isIdentContinue(source[k])) k += 1;
      this.offset = k;
      return { type: 'ident', value: source.slice(j, k), start, end: k };
    }
    this.offset = start + 1;
    return { type: 'other', value: source[start], start, end: this.offset };
  }

  readIdentOrRawIdent(start) {
    const source = this.source;
    if (source[start] === 'r' && source[start + 1] === '#' && isIdentStart(source[start + 2])) {
      let j = start + 2;
      while (isIdentContinue(source[j])) j += 1;
      this.offset = j;
      return { type: 'ident', value: source.slice(start + 2, j), start, end: j };
    }
    let j = start;
    while (isIdentContinue(source[j])) j += 1;
    this.offset = j;
    return { type: 'ident', value: source.slice(start, j), start, end: j };
  }

  readNumber(start) {
    const source = this.source;
    let j = start;
    while (j < source.length && /[0-9A-Za-z_.]/.test(source[j])) j += 1;
    this.offset = j;
    return { type: 'number', value: source.slice(start, j), start, end: j };
  }

  nextToken() {
    this.skipTrivia();
    const source = this.source;
    const start = this.offset;
    const ch = source[start];
    if (ch === undefined) return null;
    if (ch === '"') return this.readNormalString(start);
    if (ch === "'") return this.readCharOrLifetime(start);
    if (ch === 'b' || ch === 'c' || ch === 'r') {
      const stringToken = this.tryReadPrefixedString(start);
      if (stringToken !== null) return stringToken;
    }
    if (isIdentStart(ch)) return this.readIdentOrRawIdent(start);
    if (ch >= '0' && ch <= '9') return this.readNumber(start);
    this.offset += 1;
    return { type: 'punct', value: ch, start, end: this.offset };
  }

  tokenize() {
    const tokens = [];
    for (;;) {
      const token = this.nextToken();
      if (token === null) return tokens;
      tokens.push(token);
    }
  }
}

const OPEN_BRACKETS = new Map([['(', ')'], ['[', ']'], ['{', '}']]);
const CLOSE_BRACKETS = new Map([[')', '('], [']', '['], ['}', '{']]);
const CFG_ATTRIBUTES = new Set(['cfg', 'cfg_attr']);

function attributeArguments(tokens) {
  if (
    tokens.length >= 2
    && tokens[0].type === 'punct'
    && tokens[0].value === '('
    && tokens[tokens.length - 1].type === 'punct'
    && tokens[tokens.length - 1].value === ')'
  ) {
    return tokens.slice(1, -1);
  }
  return tokens;
}

function splitTopLevelCommas(tokens) {
  const chunks = [];
  let current = [];
  let depth = 0;
  for (const token of tokens) {
    if (token.type === 'punct' && OPEN_BRACKETS.has(token.value)) depth += 1;
    if (token.type === 'punct' && CLOSE_BRACKETS.has(token.value)) depth -= 1;
    if (depth === 0 && token.type === 'punct' && token.value === ',') {
      chunks.push(current);
      current = [];
      continue;
    }
    current.push(token);
  }
  if (current.length > 0) chunks.push(current);
  return chunks;
}

function isPredicateTerminator(token) {
  return token === undefined
    || (token.type === 'punct' && (token.value === ')' || token.value === ',' ||
      token.value === '='));
}

function scanPredicateTokens(tokens, source, file, hits) {
  tokens.forEach((token, index) => {
    if (token.type === 'other') {
      hits.push({
        rule: 'S2',
        file,
        line: lineOf(source, token.start),
        text: `unsupported token ${JSON.stringify(token.value)} in a cfg predicate`,
      });
      return;
    }
    if (token.type === 'ident' && token.value === 'clippy' &&
      isPredicateTerminator(tokens[index + 1])) {
      hits.push({ rule: 'S2', file, line: lineOf(source, token.start),
        text: source.slice(token.start, token.end) });
    }
  });
}

function analyzeAttributeTokens(tokens, source, file, hits) {
  if (tokens.length === 0 || tokens[0].type !== 'ident') return;
  const name = tokens[0].value;
  if (!CFG_ATTRIBUTES.has(name)) return;
  const args = attributeArguments(tokens.slice(1));
  if (name === 'cfg') {
    scanPredicateTokens(args, source, file, hits);
    return;
  }
  splitTopLevelCommas(args).forEach((chunk, index) => {
    if (chunk.length === 0) return;
    const first = chunk[0];
    if (first.type === 'ident' && CFG_ATTRIBUTES.has(first.value)) {
      analyzeAttributeTokens(chunk, source, file, hits);
      return;
    }
    if (index === 0) scanPredicateTokens(chunk, source, file, hits);
  });
}

/** Returns the `[` index of a `#[` or `#![` attribute starting at `i`, or -1. */
function attributeOpenIndex(tokens, i) {
  const token = tokens[i];
  if (token.type === 'punct' && token.value === '#') {
    const inner = tokens[i + 1]?.type === 'punct' && tokens[i + 1].value === '!';
    const bracket = tokens[i + (inner ? 2 : 1)];
    if (bracket?.type === 'punct' && bracket.value === '[') return i + (inner ? 2 : 1);
  }
  return -1;
}

function scanAttributes(tokens, source, file, hits) {
  let i = 0;
  while (i < tokens.length) {
    const open = attributeOpenIndex(tokens, i);
    if (open !== -1) {
      i = parseAttribute(tokens, open, source, file, hits);
      continue;
    }
    i += 1;
  }
}

function parseAttribute(tokens, openIndex, source, file, hits) {
  const stack = ['['];
  const body = [];
  let i = openIndex + 1;
  for (; i < tokens.length; i += 1) {
    const token = tokens[i];
    if (token.type === 'punct' && OPEN_BRACKETS.has(token.value)) {
      stack.push(token.value);
      body.push(token);
      continue;
    }
    if (token.type === 'punct' && CLOSE_BRACKETS.has(token.value)) {
      if (stack.at(-1) !== CLOSE_BRACKETS.get(token.value)) {
        throw new RustSourceError(`unbalanced ${JSON.stringify(token.value)} in attribute`,
          token.start);
      }
      stack.pop();
      if (stack.length === 0) {
        i += 1;
        break;
      }
      body.push(token);
      continue;
    }
    body.push(token);
  }
  if (stack.length !== 0) {
    throw new RustSourceError('unterminated attribute', tokens[openIndex].start);
  }
  analyzeAttributeTokens(body, source, file, hits);
  return i;
}

function scanRustSuppressions(source, file) {
  const hits = [];
  try {
    const tokens = new RustTokenizer(source).tokenize();
    scanAttributes(tokens, source, file, hits);
  } catch (error) {
    if (error instanceof RustSourceError) {
      hits.push({ rule: 'S2', file, line: lineOf(source, error.offset), text: error.message });
      return hits;
    }
    throw error;
  }
  return hits;
}

function sha256(bytes) {
  return crypto.createHash('sha256').update(bytes).digest('hex');
}

function validateRootClippyToml(text) {
  if (!text.endsWith('\n')) {
    return { line: null, message: 'root clippy.toml must be LF terminated' };
  }
  const lines = text.slice(0, -1).split('\n');
  let assignments = 0;
  let lengthAssignments = 0;
  for (let index = 0; index < lines.length; index += 1) {
    const line = lines[index];
    if (line.trim() === '') continue;
    if (line.trimStart().startsWith('#')) continue;
    if (line === 'too-many-lines-threshold = 100' && lengthAssignments === 0) {
      lengthAssignments += 1;
      continue;
    }
    if (line === PINNED_THRESHOLD_LINE) {
      assignments += 1;
      continue;
    }
    return {
      line: index + 1,
      message: `root clippy.toml line ${index + 1} is not blank, a whole-line comment, or the pinned assignment: ${JSON.stringify(line)}`,
    };
  }
  if (assignments !== 1) {
    return {
      line: null,
      message: `root clippy.toml must carry exactly one '${PINNED_THRESHOLD_LINE}' assignment; found ${assignments}`,
    };
  }
  return null;
}

function scanClippyToml(file, readBytes, hits) {
  if (file.includes('/')) {
    hits.push({ rule: 'S3', file, line: null, text: file });
    return;
  }
  if (file === '.clippy.toml') {
    hits.push({ rule: 'S3', file, line: null, text: file });
    return;
  }
  let text;
  try {
    text = new TextDecoder('utf-8', { fatal: true }).decode(readBytes(file));
  } catch {
    hits.push({ rule: 'S3', file, line: null, text: 'root clippy.toml is not valid UTF-8' });
    return;
  }
  const problem = validateRootClippyToml(text);
  if (problem !== null) {
    hits.push({ rule: 'S3', file, line: problem.line, text: problem.message });
  }
}

function scanCargoConfig(file, readBytes, hits) {
  if (!CARGO_CONFIG_RE.test(file)) return;
  if (file !== ROOT_CARGO_CONFIG) {
    hits.push({ rule: 'S4', file, line: null, text: file });
    return;
  }
  const digest = sha256(readBytes(file));
  if (digest !== ROOT_CARGO_CONFIG_SHA256) {
    hits.push({
      rule: 'S4',
      file,
      line: null,
      text: `root .cargo/config.toml must hash to ${ROOT_CARGO_CONFIG_SHA256}; got ${digest}`,
    });
  }
}

export function scanSources({ files, readSource, readBytes }) {
  const hits = [];
  for (const file of files) {
    const slash = file.lastIndexOf('/');
    const name = slash === -1 ? file : file.slice(slash + 1);
    if (name.endsWith('.rs')) {
      const source = readSource(file);
      for (const match of source.matchAll(S1_RE)) {
        hits.push({ rule: 'S1', file, line: lineOf(source, match.index), text: match[0] });
      }
      if (source.includes('clippy')) hits.push(...scanRustSuppressions(source, file));
    } else if (name === 'clippy.toml' || name === '.clippy.toml') {
      scanClippyToml(file, readBytes, hits);
    } else if (CARGO_CONFIG_RE.test(file)) {
      scanCargoConfig(file, readBytes, hits);
    }
  }
  return hits;
}

export function collectEntries({ listDir }) {
  const files = [];
  const walkerErrors = [];
  const walk = (dir) => {
    for (const entry of listDir(dir)) {
      const relative = dir === '' ? entry.name : `${dir}/${entry.name}`;
      if (entry.kind === 'symlink') {
        walkerErrors.push(`refusing to scan symbolic link ${relative}`);
        continue;
      }
      if (entry.kind === 'dir') {
        if (!SKIP_DIRS.has(entry.name)) walk(relative);
        continue;
      }
      if (entry.kind !== 'file') {
        walkerErrors.push(`refusing to scan non-regular entry ${relative}`);
        continue;
      }
      files.push(relative);
    }
  };
  walk('');
  files.sort((a, b) => {
    if (a < b) return -1;
    if (a > b) return 1;
    return 0;
  });
  return { files, walkerErrors };
}

export function scanTree({ listDir, readSource, readBytes }) {
  const { files, walkerErrors } = collectEntries({ listDir });
  const hits = walkerErrors
    .map((message) => ({ rule: 'WALKER', file: null, line: null, text: message }))
    .concat(scanSources({ files, readSource, readBytes }));
  return { files, walkerErrors, hits };
}

function formatHit(hit) {
  if (hit.file === null) return `${hit.rule} ${hit.text}`;
  const line = hit.line === null ? '' : `:${hit.line}`;
  return `${hit.rule} ${hit.file}${line}: ${hit.text}`;
}

function runScan({ listDir, readSource, readBytes, stdout, stderr, getEnv }) {
  const { files, hits } = scanTree({ listDir, readSource, readBytes });
  const prefix = getEnv('GITHUB_ACTIONS') === 'true' ? '::error::' : '';
  if (hits.length === 0) {
    stdout(`cognitive-complexity scan: ${files.length} files, no suppression found`);
    return 0;
  }
  for (const hit of hits) stderr(`${prefix}${formatHit(hit)}`);
  stderr(
    `cognitive-complexity scan: ${hits.length} suppression${hits.length === 1 ? '' : 's'} found`);
  return 1;
}

const BOOLEAN_FLAGS = new Map([
  ['--self-test', 'selfTest'],
  ['--scan-sources', 'scanSources'],
  ['--help', 'help'],
  ['--report', 'report'],
  ['--baseline-diff', 'baselineDiff'],
]);

const VALUE_FLAGS = new Map([
  ['--capture', 'capture'],
  ['--rustc-version', 'rustcVersion'],
  ['--emit', 'emit'],
  ['--workspace-root', 'workspaceRoot'],
  ['--commit', 'commit'],
  ['--base-ref', 'baseRef'],
  ['--out', 'out'],
  ['--classify-probe', 'classifyProbe'],
]);

const INT_FLAGS = new Map([
  ['--clippy-exit', 'clippyExit'],
  ['--probe-exit', 'probeExit'],
]);

function requireValue(argv, index, name) {
  const next = argv[index + 1];
  if (next === undefined || next.startsWith('--')) throw new UsageError(`${name} requires a value`);
  return next;
}

function parsePlatform(argv, i) {
  const value_ = argv[i + 1];
  if (value_ ===
    undefined) throw new UsageError('--platform requires a value: windows, linux or macos');
  if (!PLATFORMS.has(value_)) {
    throw new UsageError(
      `--platform must be one of windows, linux or macos, got ${JSON.stringify(value_)}`);
  }
  return value_;
}

function parseIntFlag(argv, i, name) {
  const raw = requireValue(argv, i, name);
  if (!/^-?\d+$/.test(raw)) {
    throw new UsageError(`${name} must be an integer, got ${JSON.stringify(raw)}`);
  }
  return Number(raw);
}

function parseMergeFiles(argv, i) {
  const files = [];
  let next = i + 1;
  while (next < argv.length && !argv[next].startsWith('--')) {
    files.push(argv[next]);
    next += 1;
  }
  return { files, nextIndex: next };
}

/** Applies the flag at `argv[i]` to `flags` and returns the index of the last argv entry it
 * consumed. */
function applyFlag(argv, i, flags) {
  const arg = argv[i];
  if (BOOLEAN_FLAGS.has(arg)) {
    flags[BOOLEAN_FLAGS.get(arg)] = true;
    return i;
  }
  if (arg === '--platform') {
    flags.platform = parsePlatform(argv, i);
    return i + 1;
  }
  if (VALUE_FLAGS.has(arg)) {
    flags[VALUE_FLAGS.get(arg)] = requireValue(argv, i, arg);
    return i + 1;
  }
  if (INT_FLAGS.has(arg)) {
    flags[INT_FLAGS.get(arg)] = parseIntFlag(argv, i, arg);
    return i + 1;
  }
  if (arg === '--merge') {
    const { files, nextIndex } = parseMergeFiles(argv, i);
    flags.merge = files;
    return nextIndex - 1;
  }
  throw new UsageError(`unknown argument: ${arg}`);
}

function selectMode(flags) {
  const modes = [];
  if (flags.selfTest) modes.push('self-test');
  if (flags.scanSources) modes.push('scan-sources');
  if (flags.capture !== undefined) modes.push('capture');
  if (flags.baselineDiff) modes.push('baseline-diff');
  if (flags.merge !== undefined) modes.push('merge');
  if (flags.classifyProbe !== undefined) modes.push('classify-probe');
  if (modes.length !== 1) {
    throw new UsageError(
      'exactly one mode is required: --self-test, --scan-sources, --capture, --baseline-diff, --merge or --classify-probe',
    );
  }
  return modes[0];
}

function captureOptions(flags) {
  if (flags.platform === undefined) {
    throw new UsageError('--capture requires --platform windows, linux or macos');
  }
  if (flags.clippyExit === undefined) throw new UsageError('--capture requires --clippy-exit <n>');
  if (flags.rustcVersion ===
    undefined) throw new UsageError('--capture requires --rustc-version <v>');
  return {
    mode: 'capture',
    captureFile: flags.capture,
    clippyExit: flags.clippyExit,
    platform: flags.platform,
    rustcVersion: flags.rustcVersion,
    report: flags.report,
    emit: flags.emit,
    workspaceRoot: flags.workspaceRoot,
    commit: flags.commit,
  };
}

function baselineDiffOptions(flags) {
  if (flags.baseRef === undefined) {
    throw new UsageError('--baseline-diff requires --base-ref <ref>');
  }
  return { mode: 'baseline-diff', baseRef: flags.baseRef };
}

function mergeOptions(flags) {
  if (flags.out === undefined) throw new UsageError('--merge requires --out <file>');
  return { mode: 'merge', mergeFiles: flags.merge, out: flags.out };
}

function classifyProbeOptions(flags) {
  if (flags.probeExit === undefined) {
    throw new UsageError('--classify-probe requires --probe-exit <n>');
  }
  return { mode: 'classify-probe', probeFile: flags.classifyProbe, probeExit: flags.probeExit };
}

const MODE_OPTIONS = new Map([
  ['capture', captureOptions],
  ['baseline-diff', baselineDiffOptions],
  ['merge', mergeOptions],
  ['classify-probe', classifyProbeOptions],
]);

function buildModeOptions(mode, flags) {
  const build = MODE_OPTIONS.get(mode);
  if (build) return build(flags);
  return { mode, platform: flags.platform };
}

export function parseArgs(argv) {
  const flags = {
    help: false,
    selfTest: false,
    scanSources: false,
    platform: undefined,
    capture: undefined,
    clippyExit: undefined,
    rustcVersion: undefined,
    report: false,
    emit: undefined,
    workspaceRoot: undefined,
    commit: undefined,
    baselineDiff: false,
    baseRef: undefined,
    merge: undefined,
    out: undefined,
    classifyProbe: undefined,
    probeExit: undefined,
  };
  for (let i = 0; i < argv.length; i += 1) i = applyFlag(argv, i, flags);
  if (flags.help) return { mode: 'help', platform: flags.platform };
  return buildModeOptions(selectMode(flags), flags);
}

/** Runs a mode; an error of one of `types` prints `<CODE>: <message>` and exits 1. */
function runReportingTyped(run, stderr, types) {
  try {
    return run();
  } catch (error) {
    if (types.some((type) => error instanceof type)) {
      stderr(`${error.code}: ${error.message}`);
      return 1;
    }
    throw error;
  }
}

export function main(argv, io = {}) {
  const stdout = io.stdout ?? ((text) => console.log(text));
  const stderr = io.stderr ?? ((text) => console.error(text));
  const getEnv = io.getEnv ?? ((name) => process.env[name]);
  let options;
  try {
    options = parseArgs(argv);
  } catch (error) {
    if (error instanceof UsageError) {
      stderr(error.message);
      stderr(USAGE);
      return 2;
    }
    throw error;
  }
  if (options.mode === 'help') {
    stdout(USAGE);
    return 0;
  }
  if (options.mode === 'self-test') return selfTest({ stdout, stderr });
  if (options.mode === 'capture') {
    return runReportingTyped(() => runCapture(options, {
      stdout,
      stderr,
      getEnv,
      readCaptureText: io.readCaptureText,
      readWorkspace: io.readWorkspace,
      readWorkspaceBytes: io.readWorkspaceBytes,
      existsWorkspace: io.existsWorkspace,
      writeText: io.writeText,
    }), stderr, [CaptureError, ConfigError, ThresholdError]);
  }
  if (options.mode === 'baseline-diff') {
    return runReportingTyped(() => runBaselineDiff(options, {
      stdout,
      stderr,
      runGit: io.runGit,
      readWorkspace: io.readWorkspace,
      existsWorkspace: io.existsWorkspace,
    }), stderr, [ConfigError]);
  }
  if (options.mode === 'merge') {
    return runReportingTyped(() => runMerge(options, {
      readInputText: io.readInputText,
      readWorkspaceBytes: io.readWorkspaceBytes,
      writeText: io.writeText,
      now: io.now,
    }), stderr, [ConfigError]);
  }
  if (options.mode === 'classify-probe') {
    return runClassifyProbe(options, { stdout, readCaptureText: io.readCaptureText });
  }
  return runScan({
    listDir: io.listDir ?? defaultListDir,
    readSource: io.readSource ?? defaultReadSource,
    readBytes: io.readBytes ?? defaultReadBytes,
    stdout,
    stderr,
    getEnv,
  });
}

function defaultListDir(dir) {
  const entries = fs.readdirSync(dir === '' ? ROOT : path.join(ROOT, dir), { withFileTypes: true });
  return entries.map((entry) => {
    if (entry.isSymbolicLink()) return { name: entry.name, kind: 'symlink' };
    if (entry.isDirectory()) return { name: entry.name, kind: 'dir' };
    if (entry.isFile()) return { name: entry.name, kind: 'file' };
    return { name: entry.name, kind: 'other' };
  });
}

function defaultReadSource(file) {
  return fs.readFileSync(path.join(ROOT, file), 'utf8');
}

function defaultReadBytes(file) {
  return fs.readFileSync(path.join(ROOT, file));
}

// ---------------------------------------------------------------------------
// The source lexer and the identity rule (phase 2)
//
// This is the part of the gate that decides what a function is. It reads a
// Rust source file as text, walks it once as a lexer (comments, strings and
// literals are opaque), and records one frame per item header that ends in
// `{`; a header ended by a depth-0 `;` opens nothing. `containerAt` returns
// the `::`-joined tokens of the frames open at a site, `idFor` builds the
// stable id and `anchorFor` hashes the text from a site to its body brace.
// Everything reads through an injectable reader so the self-test runs in
// memory; the new code is inert until phase 3 calls it.
// ---------------------------------------------------------------------------

const ITEM_KEYWORDS = new Set(['fn', 'impl', 'trait', 'mod']);
const ITEM_PREFIX_WORDS = new Set([
  'pub', 'pub(...)', 'unsafe', 'default', 'async', 'const', 'extern', 'extern-string',
]);
const NAME_RE = /^(r#)?[A-Za-z_]\w*$/;
const ANCHOR_CAP = 400;

/** The error class phase 3 turns into a failed run. */
export class CaptureError extends Error {
  constructor(message) {
    super(message);
    this.name = 'CAPTURE';
    this.code = 'CAPTURE';
  }
}

/** A failure of the gate's own configuration. */
export class ConfigError extends Error {
  constructor(message) {
    super(message);
    this.name = 'CONFIG';
    this.code = 'CONFIG';
  }
}

/** A cognitive-complexity message that does not carry the pinned denominator. */
export class ThresholdError extends Error {
  constructor(message) {
    super(message);
    this.name = 'THRESHOLD';
    this.code = 'THRESHOLD';
  }
}

/**
 * A `git` read `--baseline-diff` needed. `notFound` marks the one failure the
 * ratchet treats as adoption: the path does not exist in the base ref.
 */
class GitError extends Error {
  constructor(message, notFound = false) {
    super(message);
    this.name = 'GitError';
    this.notFound = notFound;
  }
}

function lineStartsOf(source) {
  const starts = [0];
  for (let index = 0; index < source.length; index += 1) {
    if (source[index] === '\n') starts.push(index + 1);
  }
  return starts;
}

function lineNumberAt(starts, offset) {
  let low = 0;
  let high = starts.length - 1;
  while (low < high) {
    const middle = (low + high + 1) >> 1;
    if (starts[middle] <= offset) low = middle;
    else high = middle - 1;
  }
  return low + 1;
}

/** Returns the offset just past a nested block comment, or end of source. */
function skipBlockComment(source, start) {
  let index = start;
  let depth = 0;
  while (index < source.length) {
    if (source[index] === '/' && source[index + 1] === '*') {
      depth += 1;
      index += 2;
      continue;
    }
    if (source[index] === '*' && source[index + 1] === '/') {
      depth -= 1;
      index += 2;
      if (depth === 0) return index;
      continue;
    }
    index += 1;
  }
  return source.length;
}

/**
 * Returns the offset just past a raw or byte-raw string opened at `start`,
 * where `start` points at the `r` of `r`/`br`, or -1 when the prefix is not a
 * string. A nested `#` count must close with the same count.
 */
function rawStringEnd(source, start) {
  let index = source[start] === 'r' ? start + 1 : start + 2;
  let hashes = 0;
  while (source[index] === '#') {
    hashes += 1;
    index += 1;
  }
  if (source[index] !== '"') return -1;
  const terminator = `"${'#'.repeat(hashes)}`;
  const close = source.indexOf(terminator, index + 1);
  return close === -1 ? source.length : close + terminator.length;
}

/** Reads an identifier at `start`, keeping a raw prefix as written. */
function readIdentifier(source, start) {
  let index = start;
  while (index < source.length && isIdentContinue(source[index])) index += 1;
  let value = source.slice(start, index);
  if (value === 'r' && source[index] === '#' && isIdentStart(source[index + 1])) {
    let rawEnd = index + 1;
    while (rawEnd < source.length && isIdentContinue(source[rawEnd])) rawEnd += 1;
    value = source.slice(start, rawEnd);
    index = rawEnd;
  }
  return { value, end: index };
}

function atItemPosition(previousSignificantChar, previousWord) {
  if (previousSignificantChar === '') return true;
  if (
    (previousSignificantChar === '{' || previousSignificantChar === '}'
      || previousSignificantChar === ';' || previousSignificantChar === ']')
    && previousWord === ''
  ) {
    return true;
  }
  return ITEM_PREFIX_WORDS.has(previousWord);
}

/** The offset of the next code token at or after `start`, past whitespace and comments. */
function skipTrivia(source, start) {
  let index = start;
  for (;;) {
    while (index < source.length && /\s/.test(source[index])) index += 1;
    if (source[index] === '/' && source[index + 1] === '/') {
      while (index < source.length && source[index] !== '\n') index += 1;
      continue;
    }
    if (source[index] === '/' && source[index + 1] === '*') {
      index = skipBlockComment(source, index);
      continue;
    }
    return index;
  }
}

/** True when the next code token after a `fn`/`mod`/`trait` is an identifier. */
function nextItemNameStarts(source, start) {
  const index = skipTrivia(source, start);
  if (isIdentStart(source[index])) return true;
  return source[index] === 'r' && source[index + 1] === '#' && isIdentStart(source[index + 2]);
}

function normalizeImplHeader(text) {
  return text
    .replace(/\s+/g, ' ')
    .trim()
    .replace(/(^|[^\w#])where\b[\s\S]*$/, '$1')
    .trim();
}

/**
 * Returns the offset just past the comment or literal opened at `index`, with
 * its kind, or null when `index` does not open one. Comments leave the
 * previous significant character untouched; strings clear or replace it.
 */
function opaqueEnd(source, index) {
  const ch = source[index];
  if (ch === '/' && source[index + 1] === '/') {
    return { kind: 'comment', end: lineCommentEnd(source, index) };
  }
  if (ch === '/' && source[index + 1] === '*') {
    return { kind: 'comment', end: skipBlockComment(source, index) };
  }
  if ((ch === 'r' || (ch === 'b' && source[index + 1] === 'r')) &&
    !isIdentContinue(source[index - 1])) {
    const end = rawStringEnd(source, index);
    if (end !== -1) return { kind: 'string', end };
  }
  if (ch === '"') {
    return { kind: 'string', end: quotedStringEnd(source, index) };
  }
  return null;
}

/** The offset of the `\n` ending the `//` comment at `index`, or the source length. */
function lineCommentEnd(source, index) {
  let cursor = index + 2;
  while (cursor < source.length && source[cursor] !== '\n') cursor += 1;
  return cursor;
}

/** The offset just past the `"` string opened at `index`; unterminated runs to the end. */
function quotedStringEnd(source, index) {
  let cursor = index + 1;
  while (cursor < source.length) {
    if (source[cursor] === '\\') {
      cursor = Math.min(source.length, cursor + 2);
      continue;
    }
    if (source[cursor] === '"') {
      cursor += 1;
      break;
    }
    cursor += 1;
  }
  return cursor;
}

/**
 * Walks the whole file as a lexer and returns the item frames, outermost
 * first. The frame opens at its `{` and closes at the matching `}`; a site is
 * attributed to a frame only while `open < site < close`, which keeps an item
 * out of its own frame while its inner items land under it.
 */
function lexSource(source, starts) {
  const lx = {
    source,
    starts,
    length: source.length,
    frames: [],
    stack: [],
    index: 0,
    braceDepth: 0,
    parenDepth: 0,
    previousSignificantChar: '',
    previousWord: '',
    pending: null,
    pubParenArmed: false,
    pubParenDepth: -1,
  };

  while (lx.index < lx.length) {
    const opaque = opaqueEnd(source, lx.index);
    if (opaque !== null) {
      lexOpaque(lx, opaque);
      continue;
    }
    const ch = source[lx.index];
    if (ch === "'") {
      lexQuote(lx);
      continue;
    }
    if (isIdentStart(ch) && !isIdentContinue(source[lx.index - 1])) {
      lexIdentifier(lx);
      continue;
    }
    (LEX_PUNCTUATION.get(ch) ?? lexOther)(lx, ch);
  }

  return lx.frames;
}

function lexAppend(lx, text) {
  if (lx.pending !== null) lx.pending.text += text;
}

function lexResetWord(lx, ch) {
  lx.previousSignificantChar = ch;
  lx.previousWord = '';
}

function lexOpaque(lx, opaque) {
  if (opaque.kind === 'string') {
    if (lx.source[lx.index] === '"') {
      const externBefore = lx.previousWord === 'extern';
      lx.previousSignificantChar = '"';
      lx.previousWord = externBefore ? 'extern-string' : '';
    } else {
      lexResetWord(lx, '"');
    }
  }
  lx.index = opaque.end;
}

/** A lifetime (`'a`) or a char literal (`'x'`, `'\''`), which may run to the line end. */
function lexQuote(lx) {
  const { source, length } = lx;
  if (isIdentContinue(source[lx.index + 1]) && source[lx.index + 2] !== "'") {
    lexAppend(lx, "'");
    lx.previousSignificantChar = "'";
    lx.index += 1;
    return;
  }
  let cursor = lx.index + 1;
  if (source[cursor] === '\\') cursor += 2;
  else cursor += 1;
  while (cursor < length && source[cursor] !== "'" && source[cursor] !== '\n') cursor += 1;
  lx.index = cursor >= length ? length : cursor + 1;
  lexResetWord(lx, "'");
}

function lexIdentifier(lx) {
  const { value, end } = readIdentifier(lx.source, lx.index);
  if (lx.pending !== null) {
    if (lx.pending.kind !== 'impl' && lx.pending.name === null) lx.pending.name = value;
    lx.pending.text += value;
  } else if (
    ITEM_KEYWORDS.has(value)
    && atItemPosition(lx.previousSignificantChar, lx.previousWord)
    && (value === 'impl' || nextItemNameStarts(lx.source, end))
  ) {
    lx.pending = { kind: value, name: null, text: '', kwLine: lineNumberAt(lx.starts, lx.index),
      nest: 0 };
  }
  lx.previousWord = value;
  lx.previousSignificantChar = value[value.length - 1];
  lx.pubParenArmed = value === 'pub';
  lx.index = end;
}

function lexWhitespace(lx, ch) {
  lexAppend(lx, ch);
  lx.index += 1;
}

function lexOpenParen(lx) {
  lx.parenDepth += 1;
  if (lx.pubParenArmed) {
    lx.pubParenDepth = lx.parenDepth;
    lx.pubParenArmed = false;
  }
  if (lx.pending !== null) lx.pending.nest += 1;
  lexAppend(lx, '(');
  lx.previousSignificantChar = '(';
  lx.previousWord = lx.pubParenDepth === lx.parenDepth ? 'pub(' : '';
  lx.index += 1;
}

function lexCloseParen(lx) {
  const closesPub = lx.pubParenDepth === lx.parenDepth;
  lx.parenDepth -= 1;
  if (lx.pending !== null) lx.pending.nest -= 1;
  lexAppend(lx, ')');
  lx.previousSignificantChar = ')';
  lx.previousWord = closesPub ? 'pub(...)' : '';
  if (closesPub) lx.pubParenDepth = -1;
  lx.index += 1;
}

function lexOpenBracket(lx, ch) {
  if (lx.pending !== null) lx.pending.nest += 1;
  lexAppend(lx, ch);
  lexResetWord(lx, ch);
  lx.index += 1;
}

function lexCloseBracket(lx, ch) {
  if (lx.pending !== null) lx.pending.nest -= 1;
  lexAppend(lx, ch);
  lexResetWord(lx, ch);
  lx.index += 1;
}

function lexOpenBrace(lx, ch) {
  lx.braceDepth += 1;
  if (lx.pending !== null && lx.pending.nest <= 0) {
    openFrame(lx);
  } else if (lx.pending !== null) {
    lexAppend(lx, ch);
  }
  lexResetWord(lx, ch);
  lx.index += 1;
}

/** Push the frame of the pending item header, which opens at the current `{`. */
function openFrame(lx) {
  const pending = lx.pending;
  const token = pending.kind === 'impl'
    ? `impl:${normalizeImplHeader(pending.text)}`
    : `${pending.kind}:${pending.name}`;
  const frame = {
    kind: pending.kind,
    name: pending.kind === 'impl' ? null : pending.name,
    token,
    kwLine: pending.kwLine,
    open: lx.index,
    close: lx.length,
    braceDepth: lx.braceDepth,
  };
  lx.frames.push(frame);
  lx.stack.push(frame);
  lx.pending = null;
}

function lexCloseBrace(lx, ch) {
  lexAppend(lx, ch);
  lx.braceDepth -= 1;
  if (lx.braceDepth < 0) lx.braceDepth = 0;
  while (lx.stack.length > 0 && lx.stack[lx.stack.length - 1].braceDepth > lx.braceDepth) {
    lx.stack.pop().close = lx.index;
  }
  lexResetWord(lx, ch);
  lx.index += 1;
}

function lexSemicolon(lx, ch) {
  if (lx.pending !== null && lx.pending.nest <= 0) lx.pending = null;
  else lexAppend(lx, ch);
  lexResetWord(lx, ch);
  lx.index += 1;
}

function lexOther(lx, ch) {
  if (lx.pubParenArmed) lx.pubParenArmed = false;
  lexAppend(lx, ch);
  lexResetWord(lx, ch);
  lx.index += 1;
}

// The mutually exclusive single characters with their own lexer branch; any other
// character takes lexOther.
const LEX_PUNCTUATION = new Map([
  [' ', lexWhitespace],
  ['\t', lexWhitespace],
  ['\r', lexWhitespace],
  ['\n', lexWhitespace],
  ['(', lexOpenParen],
  [')', lexCloseParen],
  ['[', lexOpenBracket],
  [']', lexCloseBracket],
  ['{', lexOpenBrace],
  ['}', lexCloseBrace],
  [';', lexSemicolon],
]);

const lexCache = new WeakMap();

function loadLexed(path, readSource) {
  let byPath = lexCache.get(readSource);
  if (byPath === undefined) {
    byPath = new Map();
    lexCache.set(readSource, byPath);
  }
  let entry = byPath.get(path);
  if (entry === undefined) {
    let source;
    try {
      source = readSource(path);
    } catch (error) {
      const reason = error instanceof Error ? error.message : String(error);
      throw new CaptureError(`cannot read source file ${path}: ${reason}`);
    }
    const starts = lineStartsOf(source);
    entry = { source, starts, frames: lexSource(source, starts) };
    byPath.set(path, entry);
  }
  return entry;
}

function offsetAt(entry, line, column) {
  const starts = entry.starts;
  if (!Number.isInteger(line) || line < 1 || line > starts.length) return entry.source.length;
  let offset = starts[line - 1];
  let remaining = Math.max(0, column - 1);
  while (remaining > 0 && offset < entry.source.length && entry.source[offset] !== '\n') {
    const codePoint = entry.source.codePointAt(offset);
    offset += codePoint > 0xffff ? 2 : 1;
    remaining -= 1;
  }
  return offset;
}

/**
 * The item frames of a file, cached per reader and path. `path` is the
 * repo-relative POSIX path the caller supplies; an unreadable file raises
 * CAPTURE rather than a silently empty result.
 */
export function lexFile(path, readSource = defaultReadSource) {
  return loadLexed(path, readSource).frames;
}

/** The `::`-joined tokens of the frames open at a site; "" at file scope. */
export function containerAt(path, line, column, readSource = defaultReadSource) {
  const entry = loadLexed(path, readSource);
  const offset = offsetAt(entry, line, column);
  return entry.frames
    .filter((frame) => frame.open < offset && offset < frame.close)
    .map((frame) => frame.token)
    .join('::');
}

/** The stable id `rust:<file>::<container>::<name>`, container omitted when empty. */
export function idFor(path, line, column, sliceText, readSource = defaultReadSource) {
  const name = typeof sliceText === 'string' && NAME_RE.test(sliceText) ? sliceText : '{closure}';
  const container = containerAt(path, line, column, readSource);
  return container === '' ? `rust:${path}::${name}` : `rust:${path}::${container}::${name}`;
}

/** How each bracket moves `anchorText`'s nesting depth (never below 0). */
const ANCHOR_NEST_DELTA = new Map([['(', 1], ['[', 1], [')', -1], [']', -1]]);

/** A `'` at `index`: a lifetime keeps the quote; a char literal is skipped whole. */
function anchorQuote(source, index) {
  if (isIdentContinue(source[index + 1]) && source[index + 2] !== "'") {
    return { text: "'", index: index + 1 };
  }
  const length = source.length;
  let cursor = index + 1;
  if (source[cursor] === '\\') cursor += 2;
  else cursor += 1;
  while (cursor < length && source[cursor] !== "'" && source[cursor] !== '\n') cursor += 1;
  return { text: '', index: cursor >= length ? length : cursor + 1 };
}

/** The normalised code text from a site to its body brace, empty when no brace. */
function anchorText(source, start) {
  const length = source.length;
  let index = start;
  let nest = 0;
  let text = '';
  while (index < length && text.length < ANCHOR_CAP) {
    const opaque = opaqueEnd(source, index);
    if (opaque !== null) {
      index = opaque.end;
      continue;
    }
    const ch = source[index];
    if (ch === "'") {
      const quote = anchorQuote(source, index);
      text += quote.text;
      index = quote.index;
      continue;
    }
    const delta = ANCHOR_NEST_DELTA.get(ch);
    if (delta !== undefined) {
      nest = Math.max(0, nest + delta);
      text += ch;
      index += 1;
      continue;
    }
    if (ch === '{') {
      text += ch;
      index += 1;
      if (nest === 0) break;
      continue;
    }
    text += ch;
    index += 1;
  }
  return text.replace(/\s+/g, ' ').trim();
}

/** The first 12 lowercase hex characters of the site's anchor text. */
export function anchorFor(path, line, column, readSource = defaultReadSource) {
  const entry = loadLexed(path, readSource);
  const offset = offsetAt(entry, line, column);
  return sha256(Buffer.from(anchorText(entry.source, offset), 'utf8')).slice(0, 12);
}

// ---------------------------------------------------------------------------
// The capture pipeline and the verdict (phase 3)
//
// `--capture` never guesses: it reprints every non-cognitive diagnostic first
// so a broken build still shows its human output, then checks the environment,
// returns Clippy's own exit code when Clippy failed, and only then reads the
// capture as a complete record (parseable, ending in `build-finished`) whose
// outcome must agree with a zero exit. The threshold is asserted from the
// clippy.toml that Clippy actually reads, then from the denominator inside each
// cognitive message. Paths are normalised against the workspace root, records
// are collapsed to distinct primary spans so the lib / lib-test duplicate pair
// counts once, and phase 2's `idFor` and `anchorFor` rebuild the identity.
// The verdict compares anchor multisets, so an equal-count replacement is one
// NEW plus one STALE rather than a pass. `--report` prints `::notice::` lines
// and returns 0; the enforcing mode prints `::error::` annotations with the
// remedial line and returns 1 on any NEW or STALE. `--emit` writes the
// observed anchors in both modes, and only when every earlier step passed.
// ---------------------------------------------------------------------------

const COGNITIVE_CODE = 'clippy::cognitive_complexity';
const BASELINE_FILE = 'cognitive-complexity.baseline.json';
const COGNITIVE_MESSAGE_RE = /^the function has a cognitive complexity of \((\d+)\/(\d+)\)$/;
const ANCHOR_RE = /^[0-9a-f]{12}$/;
const NEW_REMEDIAL =
  'Reduce the function to 25 or below. The baseline records debt at adoption and may not grow.';
const STALE_REMEDIAL =
  "Remove this entry from cognitive-complexity.baseline.json in the same pull request if the debt is gone; if instead the site's header changed, its anchor moved and the ratchet has no re-anchoring path, so reduce the function to 25 or below.";

/** Collapses `.` and `..`; null when a `..` escapes above the start. */
function normaliseSegments(pathText) {
  const segments = [];
  for (const segment of pathText.split('/')) {
    if (segment === '' || segment === '.') continue;
    if (segment === '..') {
      if (segments.length === 0) return null;
      segments.pop();
      continue;
    }
    segments.push(segment);
  }
  return segments.join('/');
}

/** `text` without its trailing run of `/`; linear, unlike `/\/+$/`. */
function trimTrailingSlashes(text) {
  let end = text.length;
  while (end > 0 && text[end - 1] === '/') end--;
  return text.slice(0, end);
}

/**
 * The workspace-relative POSIX path of a capture `file_name`, or a CAPTURE
 * error when the path is absolute outside the root or climbs above it.
 */
function normaliseCapturePath(fileName, workspaceRoot) {
  const slashed = String(fileName).replaceAll('\\', '/');
  const root = trimTrailingSlashes(String(workspaceRoot).replaceAll('\\', '/'));
  const absolute = slashed.startsWith('/') || /^[A-Za-z]:\//.test(slashed);
  let relative = slashed;
  if (absolute) {
    if (root === '' || !(slashed === root || slashed.startsWith(`${root}/`))) {
      throw new CaptureError(
        `capture path escapes the workspace root ${JSON.stringify(workspaceRoot)}: ${JSON.stringify(fileName)}`,
      );
    }
    relative = slashed.slice(root.length).replace(/^\/+/, '');
  }
  const normalised = normaliseSegments(relative);
  if (normalised === null) {
    throw new CaptureError(
      `capture path escapes the workspace root ${JSON.stringify(workspaceRoot)}: ${JSON.stringify(fileName)}`,
    );
  }
  return normalised;
}

/** Section 4's top-level fields: object, version, threshold and toolchain. */
function validateBaselineHeader(document, rustcVersion) {
  if (document === null || typeof document !== 'object' || Array.isArray(document)) {
    throw new ConfigError('baseline must be a JSON object');
  }
  if (document.version !== 1) {
    throw new ConfigError(`baseline version must be 1, got ${JSON.stringify(document.version)}`);
  }
  if (document.threshold !== 25) {
    throw new ConfigError(
      `baseline threshold must be 25, got ${JSON.stringify(document.threshold)}`);
  }
  if (rustcVersion === undefined) {
    // `--baseline-diff` has no run toolchain to agree with, but the refresh
    // comparison still needs a version string.
    if (typeof document.toolchain !== 'string' || document.toolchain === '') {
      throw new ConfigError(
        'baseline toolchain must be a non-empty string, got '
          + JSON.stringify(document.toolchain),
      );
    }
  } else if (document.toolchain !== rustcVersion) {
    throw new ConfigError(
      `baseline toolchain must be ${JSON.stringify(rustcVersion)}, `
        + `got ${JSON.stringify(document.toolchain)}`,
    );
  }
}

/** One platform's anchors: non-empty, 12 lowercase hex characters each, sorted. */
function validateBaselineAnchors(entry, platform, anchors) {
  if (!Array.isArray(anchors) || anchors.length === 0) {
    throw new ConfigError(
      `baseline entry ${entry.id}.sites.${platform} must be a non-empty array`);
  }
  for (let index = 0; index < anchors.length; index += 1) {
    if (typeof anchors[index] !== 'string' || !ANCHOR_RE.test(anchors[index])) {
      throw new ConfigError(
        `baseline anchor ${JSON.stringify(anchors[index])} in ${entry.id}.sites.${platform} `
          + 'must be 12 lowercase hex characters',
      );
    }
    if (index > 0 && anchors[index] < anchors[index - 1]) {
      throw new ConfigError(`baseline entry ${entry.id}.sites.${platform} must be sorted`);
    }
  }
}

/** One entry after `previousId`: its id order, then its per-platform sites. */
function validateBaselineEntry(entry, previousId) {
  if (entry === null || typeof entry !== 'object' || Array.isArray(entry)) {
    throw new ConfigError('baseline entries must be objects');
  }
  if (typeof entry.id !== 'string' || entry.id === '') {
    throw new ConfigError('baseline entry id must be a non-empty string');
  }
  if (previousId !== null && entry.id <= previousId) {
    throw new ConfigError(
      `baseline entries must be sorted by id and unique; ${JSON.stringify(entry.id)} `
        + `follows ${JSON.stringify(previousId)}`,
    );
  }
  const sites = entry.sites;
  if (sites === null || typeof sites !== 'object' || Array.isArray(sites)) {
    throw new ConfigError(`baseline entry ${entry.id} sites must be an object`);
  }
  const platforms = Object.keys(sites);
  if (platforms.length === 0) {
    throw new ConfigError(`baseline entry ${entry.id} sites must not be empty`);
  }
  for (const platform of platforms) {
    if (!PLATFORMS.has(platform)) {
      throw new ConfigError(
        `baseline entry ${entry.id} has unknown platform ${JSON.stringify(platform)}`);
    }
    validateBaselineAnchors(entry, platform, sites[platform]);
  }
}

/** Validates section 4's schema, then the threshold and toolchain agreement. */
function validateBaseline(document, rustcVersion) {
  validateBaselineHeader(document, rustcVersion);
  if (!Array.isArray(document.entries)) {
    throw new ConfigError('baseline entries must be an array');
  }
  let previousId = null;
  for (const entry of document.entries) {
    validateBaselineEntry(entry, previousId);
    previousId = entry.id;
  }
}

/** The `runCapture` hooks: each `io` entry, or the real process and filesystem. */
function captureIo(options, io) {
  const workspaceRoot = options.workspaceRoot ?? ROOT;
  return {
    stderr: io.stderr ?? ((text) => console.error(text)),
    getEnv: io.getEnv ?? ((name) => process.env[name]),
    workspaceRoot,
    readCaptureText: io.readCaptureText ?? ((file) => fs.readFileSync(file, 'utf8')),
    readWorkspace:
      io.readWorkspace ?? ((file) => fs.readFileSync(path.join(workspaceRoot, file), 'utf8')),
    readWorkspaceBytes:
      io.readWorkspaceBytes ?? ((file) => fs.readFileSync(path.join(workspaceRoot, file))),
    existsWorkspace:
      io.existsWorkspace ?? ((file) => fs.existsSync(path.join(workspaceRoot, file))),
    writeText: io.writeText ?? ((file, text) => fs.writeFileSync(file, text)),
  };
}

/** Pushes every `{` line's JSON; returns the first line that does not parse, or null. */
function parseCaptureLines(captureText, records) {
  for (const line of captureText.split('\n')) {
    if (!line.startsWith('{')) continue;
    try {
      records.push(JSON.parse(line));
    } catch {
      return line;
    }
  }
  return null;
}

/** Step 1's read: the capture text, its read error and its parsed records. */
function readCaptureRecords(readCaptureText, captureFile) {
  let captureText = null;
  let readError = null;
  try {
    captureText = readCaptureText(captureFile);
  } catch (error) {
    readError = error;
  }
  const records = [];
  let parseError = null;
  if (typeof captureText === 'string') parseError = parseCaptureLines(captureText, records);
  return { captureText, readError, records, parseError };
}

/** Step 1's render: every non-cognitive compiler message, rendered text first. */
function renderOtherDiagnostics(records, stderr) {
  for (const record of records) {
    if (record?.reason !== 'compiler-message') continue;
    if (record.message?.code?.code === COGNITIVE_CODE) continue;
    const rendered = record.message?.rendered;
    const text =
      typeof rendered === 'string' && rendered.length > 0 ? rendered : record.message?.message;
    if (typeof text === 'string' && text.length > 0) stderr(text);
  }
}

/** Step 2: either variable silences the whole run while leaving exit 0. */
function checkLintEnvironment(getEnv) {
  if (getEnv('CLIPPY_CONF_DIR') !== undefined) {
    throw new ConfigError('CLIPPY_CONF_DIR is set; it silences the cognitive-complexity lint');
  }
  for (const name of ['RUSTFLAGS', 'CARGO_ENCODED_RUSTFLAGS']) {
    const value = getEnv(name);
    if (typeof value === 'string' && (value.includes('cap-lints') || value.includes('cognitive'))) {
      throw new ConfigError(
        `${name} contains ${JSON.stringify(value)}; it silences the cognitive-complexity lint`,
      );
    }
  }
}

/** Step 4: integrity first, then outcome. An empty capture is never "clean". */
function checkCaptureIntegrity(captureFile, capture) {
  const { captureText, readError, records, parseError } = capture;
  if (readError !== null) {
    const reason = readError instanceof Error ? readError.message : String(readError);
    throw new CaptureError(`cannot read ${captureFile}: ${reason}`);
  }
  if (captureText.length === 0) {
    throw new CaptureError(`${captureFile} is empty`);
  }
  if (parseError !== null) {
    throw new CaptureError(
      `${captureFile} has a line starting with '{' that does not parse: `
        + JSON.stringify(parseError.slice(0, 120)),
    );
  }
  // A terminal build-finished is what makes the capture a complete record:
  // records after it mean a second run was truncated into the same file.
  const finished = records.at(-1);
  if (finished?.reason !== 'build-finished') {
    throw new CaptureError(`${captureFile} has no terminal build-finished record`);
  }
  if (finished.success !== true) {
    throw new CaptureError(
      `${captureFile} reports build-finished success ${JSON.stringify(finished.success)}`
        + ' while clippy exited 0',
    );
  }
}

/** Step 5: the threshold file. Clippy 1.97.1 gives a root .clippy.toml precedence. */
function checkRootClippyTomlFile(existsWorkspace, readWorkspaceBytes) {
  if (existsWorkspace('.clippy.toml')) {
    throw new ConfigError(
      'root .clippy.toml exists and takes precedence over clippy.toml; remove it');
  }
  let tomlBytes;
  try {
    tomlBytes = readWorkspaceBytes('clippy.toml');
  } catch (error) {
    const reason = error instanceof Error ? error.message : String(error);
    throw new ConfigError(`cannot read root clippy.toml: ${reason}`);
  }
  let tomlText;
  try {
    tomlText = new TextDecoder('utf-8', { fatal: true }).decode(tomlBytes);
  } catch {
    throw new ConfigError('root clippy.toml is not valid UTF-8');
  }
  const tomlProblem = validateRootClippyToml(tomlText);
  if (tomlProblem !== null) throw new ConfigError(tomlProblem.message);
}

/** Step 6: the baseline. An absent document is only legal under --report. */
function loadCaptureBaseline(options, readWorkspace) {
  let baselineText = null;
  try {
    baselineText = readWorkspace(BASELINE_FILE);
  } catch {
    baselineText = null;
  }
  if (baselineText === null) {
    if (!options.report) throw new CaptureError(`${BASELINE_FILE} not found`);
    return {
      version: 1,
      issue: 2234,
      threshold: 25,
      toolchain: options.rustcVersion,
      capturedFrom: null,
      capturedAt: null,
      entries: [],
    };
  }
  let parsed;
  try {
    parsed = JSON.parse(baselineText);
  } catch {
    throw new ConfigError(`${BASELINE_FILE} is not valid JSON`);
  }
  validateBaseline(parsed, options.rustcVersion);
  return parsed;
}

/** Step 7: threshold in the data: every cognitive message carries the pinned 25. */
function checkPinnedDenominator(cognitiveRecords) {
  for (const record of cognitiveRecords) {
    const message = record.message?.message;
    const match = typeof message === 'string' ? COGNITIVE_MESSAGE_RE.exec(message) : null;
    if (match?.[2] !== '25') {
      throw new ThresholdError(
        'cognitive-complexity message does not carry the pinned denominator 25: '
          + JSON.stringify(message),
      );
    }
  }
}

/** The highlighted text of a span's first line, undefined when the span has none. */
function spanSliceText(span) {
  const selection = Array.isArray(span.text) ? span.text[0] : undefined;
  return selection === undefined
    ? undefined
    : selection.text.slice(selection.highlight_start - 1, selection.highlight_end - 1);
}

/**
 * Steps 8 and 9. Normalise the path, then collapse to distinct primary spans. The
 * whole span is the separating key: (file, line_start) merges two sites that
 * share a line but are separated by column.
 */
function collectCaptureSites(cognitiveRecords, workspaceRoot) {
  const sites = new Map();
  for (const record of cognitiveRecords) {
    const span = (record.message.spans ?? []).find((candidate) => candidate?.is_primary === true);
    if (span === undefined) {
      throw new CaptureError(
        'cognitive-complexity message carries no primary span: '
          + JSON.stringify(record.message.message),
      );
    }
    const file = normaliseCapturePath(span.file_name, workspaceRoot);
    const key = [file, span.line_start, span.line_end, span.column_start,
      span.column_end].join('\u0000');
    if (sites.has(key)) continue;
    sites.set(key, {
      file,
      line: span.line_start,
      column: span.column_start,
      sliceText: spanSliceText(span),
      rendered: typeof record.message.rendered === 'string' ? record.message.rendered : null,
    });
  }
  return sites;
}

/** Steps 10 and 11. Phase 2's identity rule, exactly, and the sorted anchors per id. */
function observeCaptureSites(sites, readWorkspace) {
  const observed = new Map();
  const renderedByAnchor = new Map();
  for (const site of sites.values()) {
    const id = idFor(site.file, site.line, site.column, site.sliceText, readWorkspace);
    const anchor = anchorFor(site.file, site.line, site.column, readWorkspace);
    if (!observed.has(id)) observed.set(id, []);
    observed.get(id).push(anchor);
    const anchorKey = `${id}\u0000${anchor}`;
    if (!renderedByAnchor.has(anchorKey)) renderedByAnchor.set(anchorKey, site.rendered);
  }
  for (const anchors of observed.values()) anchors.sort();
  return { observed, renderedByAnchor };
}

/** Step 14. Emission, after steps 2 to 11 all passed and before the verdict. */
function emitObserved(options, observed, writeText) {
  const entries = [...observed.keys()]
    .sort(compareLexically)
    .map((id) => ({ id, anchors: observed.get(id) }));
  const document = {
    platform: options.platform,
    commit: options.commit ?? null,
    rustcVersion: options.rustcVersion,
    entries,
  };
  writeText(options.emit, `${JSON.stringify(document, null, 2)}\n`);
}

/** How many times each anchor occurs in a baseline anchor list. */
function anchorCounts(baselineAnchors) {
  const remaining = new Map();
  for (const anchor of baselineAnchors ?? []) {
    remaining.set(anchor, (remaining.get(anchor) ?? 0) + 1);
  }
  return remaining;
}

/** Step 12 for one id: its NEW anchors, then (with a baseline) its STALE ones. */
function diffIdAnchors(id, observedAnchors, baselineAnchors, renderedByAnchor, findings) {
  const remaining = anchorCounts(baselineAnchors);
  for (const anchor of observedAnchors) {
    const count = remaining.get(anchor) ?? 0;
    if (count === 0) {
      findings.newFindings.push({
        id,
        anchor,
        observed: observedAnchors.length,
        baseline: baselineAnchors === undefined ? 'absent' : baselineAnchors.length,
        rendered: renderedByAnchor.get(`${id}\u0000${anchor}`) ?? null,
      });
    } else {
      remaining.set(anchor, count - 1);
    }
  }
  if (baselineAnchors === undefined) return;
  for (const [anchor, count] of remaining) {
    if (count > 0) {
      findings.staleFindings.push({
        id,
        anchor,
        observed: observedAnchors.length === 0 ? 'none' : observedAnchors.length,
        baseline: baselineAnchors.length,
      });
    }
  }
}

/** Step 12. Anchor multisets, not counts: an equal-count replacement is refused. */
function diffCaptureAnchors(platform, observed, baselineDocument, renderedByAnchor) {
  const baselineById = new Map(baselineDocument.entries.map((entry) => [entry.id, entry]));
  const ids = [...new Set([...observed.keys(), ...baselineById.keys()])].sort(compareLexically);
  const findings = { newFindings: [], staleFindings: [] };
  for (const id of ids) {
    const entry = baselineById.get(id);
    const baselineAnchors = entry === undefined ? undefined : entry.sites[platform];
    diffIdAnchors(id, observed.get(id) ?? [], baselineAnchors, renderedByAnchor, findings);
  }
  return findings;
}

/** The NEW line of one capture finding, after its Actions prefix. */
function newFindingLine(prefix, finding, platform) {
  return `${prefix}NEW cognitive complexity above 25: ${finding.id}#${finding.anchor} `
    + `(observed ${finding.observed}, baseline ${finding.baseline}) on ${platform}`;
}

/** The STALE line of one capture finding, after its Actions prefix. */
function staleFindingLine(prefix, finding, platform) {
  return `${prefix}STALE baseline entry: ${finding.id}#${finding.anchor} `
    + `(baseline ${finding.baseline}, observed ${finding.observed}) on ${platform}`;
}

/** Step 13. Report mode never emits an Actions error annotation and never fails. */
function reportCaptureFindings(findings, accepted, platform, underActions, stderr) {
  const prefix = underActions ? '::notice::' : '';
  for (const finding of findings.newFindings) {
    if (finding.rendered !== null) stderr(finding.rendered);
    stderr(newFindingLine(prefix, finding, platform));
  }
  for (const finding of findings.staleFindings) {
    stderr(staleFindingLine(prefix, finding, platform));
  }
  for (const entry of accepted.unusedEntries) stderr(
    `${prefix}${staleAllowlistLine(entry, platform)}`);
  return 0;
}

/** The verdict: every finding with its remedial line, then the exit code. */
function judgeCaptureFindings(findings, accepted, platform, underActions, stderr) {
  const prefix = underActions ? '::error::' : '';
  for (const entry of accepted.unusedEntries) {
    stderr(`${prefix}${staleAllowlistLine(entry, platform)}`);
    stderr(STALE_ALLOWLIST_REMEDIAL);
  }
  for (const finding of findings.newFindings) {
    if (finding.rendered !== null) stderr(finding.rendered);
    stderr(newFindingLine(prefix, finding, platform));
    stderr(NEW_REMEDIAL);
  }
  for (const finding of findings.staleFindings) {
    stderr(staleFindingLine(prefix, finding, platform));
    stderr(STALE_REMEDIAL);
  }
  if (accepted.unusedEntries.length > 0) return STALE_ALLOWLIST_EXIT;
  return findings.newFindings.length > 0 || findings.staleFindings.length > 0 ? 1 : 0;
}

/**
 * The `--capture` mode, in the order of section 5. Returns an exit code; every
 * failure throws a typed error that `main` prints as `<CODE>: <message>`.
 */
export function runCapture(options, io = {}) {
  const hooks = captureIo(options, io);
  const { stderr, getEnv, readWorkspace } = hooks;

  // 1. Render first, before anything can fail, so a broken build still shows
  // its diagnostics. Cognitive messages are left to the verdict's own lines.
  const capture = readCaptureRecords(hooks.readCaptureText, options.captureFile);
  const { records } = capture;
  renderOtherDiagnostics(records, stderr);

  // 2. Environment.
  checkLintEnvironment(getEnv);

  // 3. Clippy's own failure is the answer; the ratchet is not consulted.
  if (options.clippyExit !== 0) {
    stderr(`cognitive gate not evaluated: clippy exited ${options.clippyExit}`);
    return options.clippyExit;
  }

  // 4 to 6. Capture integrity, threshold file, baseline.
  checkCaptureIntegrity(options.captureFile, capture);
  checkRootClippyTomlFile(hooks.existsWorkspace, hooks.readWorkspaceBytes);
  const baselineDocument = loadCaptureBaseline(options, readWorkspace);

  // 7 to 11. Pinned threshold, distinct sites, identities and anchors.
  const cognitiveRecords = records.filter(
    (record) =>
      record?.reason === 'compiler-message' && record.message?.code?.code === COGNITIVE_CODE,
  );
  checkPinnedDenominator(cognitiveRecords);
  const sites = collectCaptureSites(cognitiveRecords, hooks.workspaceRoot);
  const { observed, renderedByAnchor } = observeCaptureSites(sites, readWorkspace);

  // 14. Emission, after steps 2 to 11 all passed and before the verdict.
  if (options.emit !== undefined) emitObserved(options, observed, hooks.writeText);

  // 12. Anchor multisets, not counts.
  const findings = diffCaptureAnchors(options.platform, observed, baselineDocument,
    renderedByAnchor);

  // 12b. Accepted findings. A function moved with an identical anchor
  // pairs its NEW with its STALE; the rest must match sanitizing.allowlist.json,
  // and an allowlist entry that matches nothing fails like a STALE.
  const accepted = acceptFindings(findings.newFindings, findings.staleFindings,
    readAllowlistEntries(readWorkspace));
  findings.newFindings.splice(0, findings.newFindings.length, ...accepted.newFindings);
  findings.staleFindings.splice(0, findings.staleFindings.length, ...accepted.staleFindings);
  const stdout = io.stdout ?? ((text) => console.log(text));
  stdout(`cognitive gate: ACCEPTED ${accepted.count} finding(s) on ${options.platform} `
    + `(${accepted.reanchored} re-anchored by hash, `
    + `${accepted.count - accepted.reanchored} from ${ALLOWLIST_FILE})`);

  // 13. Report mode never emits an Actions error annotation and never fails.
  const underActions = getEnv('GITHUB_ACTIONS') === 'true';
  if (options.report) {
    return reportCaptureFindings(findings, accepted, options.platform, underActions, stderr);
  }
  return judgeCaptureFindings(findings, accepted, options.platform, underActions, stderr);
}

/** Tells an unused allowlist entry apart from a NEW or STALE baseline finding (1). */
const STALE_ALLOWLIST_EXIT = 3;

const STALE_ALLOWLIST_REMEDIAL =
  `Remove this entry from ${ALLOWLIST_FILE}; the finding it accepted is gone.`;

function staleAllowlistLine(entry, platform) {
  return `STALE allowlist entry: rust:${entry.path}::${entry.symbol}#${entry.hash} (${entry.rule}) matches no finding on ${platform}`;
}

/** The `cog` entries of the versioned allowlist; an absent file accepts nothing. */
function readAllowlistEntries(readWorkspace) {
  let text;
  try {
    text = readWorkspace(ALLOWLIST_FILE);
  } catch {
    return [];
  }
  try {
    return parseAllowlist(text).filter((entry) => entry.gate === 'cog');
  } catch (error) {
    throw new ConfigError(error.message);
  }
}

/**
 * Splits NEW and STALE findings into accepted and remaining. A NEW whose
 * anchor equals a STALE's anchor under another id is the same function moved
 * to another file (re-anchor by hash). The rest match `rule`, `path`,
 * `symbol` and `hash` of an allowlist entry; entries left unused are returned.
 */
function acceptFindings(newFindings, staleFindings, entries) {
  const staleLeft = [...staleFindings];
  const newLeft = [];
  let reanchored = 0;
  for (const finding of newFindings) {
    const index = staleLeft.findIndex((stale) => stale.anchor === finding.anchor &&
      stale.id !== finding.id);
    if (index === -1) {
      newLeft.push(finding);
    } else {
      staleLeft.splice(index, 1);
      reanchored += 2;
    }
  }
  const used = new Set();
  const listed = (rule) => (finding) => {
    const entry = entries.find((candidate) => !used.has(candidate) && candidate.rule === rule
      && `rust:${candidate.path}::${candidate.symbol}` === finding.id &&
        candidate.hash === finding.anchor);
    if (entry === undefined) return true;
    used.add(entry);
    return false;
  };
  const remainingNew = newLeft.filter(listed('new'));
  const remainingStale = staleLeft.filter(listed('stale'));
  return {
    newFindings: remainingNew,
    staleFindings: remainingStale,
    unusedEntries: entries.filter((entry) => !used.has(entry)),
    reanchored,
    count: reanchored + used.size,
  };
}

// ---------------------------------------------------------------------------
// The baseline ratchet (phase 4)
//
// `--baseline-diff` validates both documents against phase 3's schema, then
// compares anchor multisets per `(id, platform)`: the array length is never
// the test, so `[a, b]` becoming `[a, c]` is one addition and one removal.
// Growth is exempt only for a strictly higher toolchain when the diff touches
// no `.rs` file; a removal must touch its file or name one that is gone.
// ---------------------------------------------------------------------------

const GROW_REMEDIAL = 'The baseline may only shrink. Regenerating it does not legitimise new debt.';
const REMOVE_REMEDIAL =
  'A shrink is only credible where the pull request changed the code. Include that file, or explain the removal in a toolchain-refresh pull request.';

/** Parses and validates one phase 3 baseline document. */
function parseBaselineDocument(text, label) {
  let parsed;
  try {
    parsed = JSON.parse(text);
  } catch {
    throw new ConfigError(`${label} is not valid JSON`);
  }
  validateBaseline(parsed, undefined);
  return parsed;
}

/** The file path an id records: between `rust:` and the first `::`. */
function filePathOfId(id) {
  const rest = id.startsWith('rust:') ? id.slice('rust:'.length) : id;
  const separator = rest.indexOf('::');
  return separator === -1 ? rest : rest.slice(0, separator);
}

/** Returns > 0 when `head` is strictly higher than `base`, component-wise. */
function compareToolchainVersions(base, head) {
  const baseParts = base.split('.');
  const headParts = head.split('.');
  for (const part of [...baseParts, ...headParts]) {
    if (!/^\d+$/.test(part)) {
      throw new ConfigError(
        `toolchain versions must be numeric, component by component: ${JSON.stringify(base)} versus ${JSON.stringify(head)}`,
      );
    }
  }
  const length = Math.max(baseParts.length, headParts.length);
  for (let index = 0; index < length; index += 1) {
    const difference = Number(headParts[index] ?? '0') - Number(baseParts[index] ?? '0');
    if (difference !== 0) return difference > 0 ? 1 : -1;
  }
  return 0;
}

// `git` is never resolved through PATH (javascript:S4036): the candidates are
// the fixed, installer-owned locations the Git for Windows installer and the
// POSIX system packages use. The first runnable candidate wins and is cached.
const POSIX_GIT_CANDIDATES = ['/usr/bin/git', '/bin/git', '/usr/local/bin/git',
  '/opt/homebrew/bin/git'];
const WINDOWS_GIT_ROOTS = [
  ['ProgramFiles', String.raw`C:\Program Files`],
  ['ProgramW6432', String.raw`C:\Program Files`],
  ['ProgramFiles(x86)', String.raw`C:\Program Files (x86)`],
];

function gitExecutableCandidates() {
  if (process.platform !== 'win32') return POSIX_GIT_CANDIDATES;
  const candidates = [];
  for (const [name, fallback] of WINDOWS_GIT_ROOTS) {
    const root = process.env[name] || fallback;
    candidates.push(
      path.join(root, 'Git', 'cmd', 'git.exe'),
      path.join(root, 'Git', 'bin', 'git.exe'),
    );
  }
  return candidates;
}

function isRunnableFile(file) {
  try {
    fs.accessSync(file, fs.constants.X_OK);
    return fs.statSync(file).isFile();
  } catch {
    return false;
  }
}

let resolvedGitExecutable = null;

function resolveGitExecutable() {
  if (resolvedGitExecutable !== null) return resolvedGitExecutable;
  const candidate = gitExecutableCandidates().find(isRunnableFile);
  if (candidate === undefined) {
    throw new GitError('cannot find git in a fixed location', false);
  }
  resolvedGitExecutable = candidate;
  return candidate;
}

/** Runs git from the repository root; a missing path is a typed, non-fatal case. */
function defaultRunGit(args) {
  const git = resolveGitExecutable();
  const result = spawnSync(git, args, { cwd: ROOT, encoding: 'utf8' });
  if (result.error !== undefined) throw new GitError(result.error.message, false);
  if (result.status !== 0) {
    const message =
      String(result.stderr ?? '').trim() || `git ${args.join(' ')} exited ${result.status}`;
    const notFound =
      result.status === 128
      && (/does not exist in/i.test(message) || /exists on disk, but not in/i.test(message));
    throw new GitError(message, notFound);
  }
  return String(result.stdout ?? '');
}

// Is a historical shrink only, never an exception to baseline growth.
const HISTORICAL_3319_FILE = 'src-tauri/src/phone/mailbox/self_switch.rs';
const HISTORICAL_3319_ID = 'rust:' + HISTORICAL_3319_FILE
  + '::impl:MailboxPoller::resolve_repo_path';
const HISTORICAL_3319_ANCHOR = '81f48c31ba89';
const HISTORICAL_3319_BASELINE = '461937d898eaa388f0e4bb102d479be1fe462e87';
const HISTORICAL_3319_SOURCE = '735d686ea90efeb7248ed2b07ad4b7adadd24cc6';

function historical3319Shrink({ baseRef, baseDocument, headDocument, diffSet,
  additions, removals, runGit, readWorkspace, existsWorkspace }) {
  if (additions.length !== 0 || baseDocument.toolchain !== '1.98.1'
      || headDocument.toolchain !== '1.98.1' || diffSet.has(HISTORICAL_3319_FILE)) return false;
  const entry = baseDocument.entries.find((e) => e.id === HISTORICAL_3319_ID);
  if (entry === undefined || headDocument.entries.some((e) => e.id === HISTORICAL_3319_ID)) {
    return false;
  }
  const platforms = ['windows', 'linux', 'macos'];
  if (Object.keys(entry.sites).length !== 3 || !platforms.every((platform) => {
    const sites = entry.sites[platform];
    return sites?.length === 1 && sites[0] === HISTORICAL_3319_ANCHOR;
  })) return false;
  if (removals.filter((r) => r.id === HISTORICAL_3319_ID).length !== 3) return false;
  try {
    if (!existsWorkspace(HISTORICAL_3319_FILE)) return false;
    readWorkspace(HISTORICAL_3319_FILE);
    return runGit(['rev-parse', baseRef + ':' + BASELINE_FILE]).trim()
        === HISTORICAL_3319_BASELINE
      && runGit(['rev-parse', baseRef + ':' + HISTORICAL_3319_FILE]).trim()
        === HISTORICAL_3319_SOURCE
      && runGit(['rev-parse', 'HEAD:' + HISTORICAL_3319_FILE]).trim()
        === HISTORICAL_3319_SOURCE
      && runGit(['hash-object', '--path=' + HISTORICAL_3319_FILE,
        HISTORICAL_3319_FILE]).trim() === HISTORICAL_3319_SOURCE;
  } catch {
    return false;
  }
}

// Delegated historical cleanup: frozen identities and Git blobs, never growth.
const HISTORICAL_3527_SITES = [
  ["rust:src-tauri/src/agent_update.rs::impl:TargetProcessOwner::settle", 'a3d53f9cd47b'],
  ["rust:src-tauri/src/agent_version.rs::impl:ProbeProcessOwner::settle", '059ee76b179f'],
  ["rust:src-tauri/src/cli/send.rs::execute", '59138f0839a8'],
  ["rust:src-tauri/src/commands/ac_discovery.rs::discover_ac_agents", '6ebd70a2edba'],
  ["rust:src-tauri/src/commands/ac_discovery.rs::discover_project_inner", 'b5d5eb92c7cf'],
  ["rust:src-tauri/src/loops/delivery.rs::deliver_loop_prompt", 'dde9f0bac0a2'],
  ["rust:src-tauri/src/phone/mailbox/internal_delivery.rs::impl:MailboxPoller::d"
    + "eliver_internal_system_wake", 'bb794053ede9'],
  ["rust:src-tauri/src/phone/mailbox/pty_artifact.rs::impl:MailboxPoller::proces"
    + "s_pty_input_file", '34a3d771ff0c'],
  ["rust:src-tauri/src/phone/mailbox/pty_authority.rs::impl:MailboxPoller::spawn"
    + "_pty_input_target", '0e2097deada7'],
  ["rust:src-tauri/src/phone/mailbox/session_lookup.rs::impl:MailboxPoller::hand"
    + "le_close_session", '1d959a229655'],
  ["rust:src-tauri/src/pty/container_backend.rs::impl:ContainerTransportBackend:"
    + ":stop_all_started_containers_blocking", 'a5be566e0b77'],
  ["rust:src-tauri/src/pty/remote_watcher.rs::impl:RemoteSweeper::run_round", '1592dfac14cb'],
  ["rust:src-tauri/src/resource_monitor/registry.rs::impl:ResourceMonitorState::"
    + "kill_group_inner", '2b38f536fd94'],
  ["rust:src-tauri/src/session/auto_close.rs::tick", '75fe61f787ea'],
  ["rust:src-tauri/src/session/context_alerts.rs::run_context_alert_actor", '3e40c43d5adf'],
  ["rust:src-tauri/src/telegram/bridge.rs::poll_task", 'eb863678ef0e'],
  ["rust:src-tauri/src/telegram/codex_watcher.rs::watch_loop", '7ddd274890a3'],
  ["rust:src-tauri/src/web/commands.rs::dispatch_inner", 'b6351f6c625d'],
];
const HISTORICAL_3527_PINS = [
  ['src-tauri/src/agent_update.rs',
    'bb51f026782c13e7145db93431dac9900497e4e2'],
  ['src-tauri/src/agent_version.rs',
    '9ec0ce4ec0ce1be9a666a5004837e6ff154b0a18'],
  ['src-tauri/src/cli/send.rs',
    '2f3807b01640ec5dfeadd683b0ed59be26c4d517'],
  ['src-tauri/src/commands/ac_discovery.rs',
    'fce11c7dc6d70f66ac4b6bf3ca8bcbae65404b6a'],
  ['src-tauri/src/loops/delivery.rs',
    'e31ea40640201b2ead5b94d3fb62ed55dc998e4e'],
  ['src-tauri/src/phone/mailbox/internal_delivery.rs',
    '8b816cbe3ba4eed6b526a2cc438ca395005e5723'],
  ['src-tauri/src/phone/mailbox/pty_artifact.rs',
    '4fd9ef31a12ae62d136e62a2a9c8cc9be94fadcb'],
  ['src-tauri/src/phone/mailbox/pty_authority.rs',
    'b948e10325b9835eee2c6854148fb8b24fb4c2c5'],
  ['src-tauri/src/phone/mailbox/session_lookup.rs',
    'dd99352c886301996d255defca61084555d0dd8d'],
  ['src-tauri/src/pty/container_backend.rs',
    'c249c904c709ff9943d85ba9924e79f979d9ce95'],
  ['src-tauri/src/pty/remote_watcher.rs',
    '2dd99c0c520c21f6f4125980108ed8a89ee2de51'],
  ['src-tauri/src/resource_monitor/registry.rs',
    '56882685cc2e471dfb7082c38ac068336ecfedf2'],
  ['src-tauri/src/session/auto_close.rs',
    '708f8eaf97cf871ab9e631a5b918b5691c5e247f'],
  ['src-tauri/src/session/context_alerts.rs',
    '6af89b72446263f44de859b9941c2c33462a07ba'],
  ['src-tauri/src/telegram/bridge.rs',
    '73c16c1266c54ae6af29e67bc5b9b2ca9099d20e'],
  ['src-tauri/src/telegram/codex_watcher.rs',
    '17c455ebe6104696dd18c9e28deed06fb951df87'],
  ['src-tauri/src/web/commands.rs',
    'c503a550eb73e6e93d9b90c46497ac1cfa273e22'],
];
const HISTORICAL_3527_BASELINE = '775da4366730fe0e1e5a3d3262e1e038a0441ac5';

function historical3527Equal(left, right) {
  if (left === right) return true;
  if (left === null || right === null || typeof left !== 'object'
      || typeof right !== 'object' || Array.isArray(left) !== Array.isArray(right)) return false;
  if (Array.isArray(left)) {
    return left.length === right.length
      && left.every((value, index) => historical3527Equal(value, right[index]));
  }
  const keys = Object.keys(left);
  return keys.length === Object.keys(right).length && keys.every((key) =>
    Object.hasOwn(right, key) && historical3527Equal(left[key], right[key]));
}

function historical3527Without(value, key) {
  return Object.fromEntries(Object.entries(value).filter(([name]) => name !== key));
}

function historical3527Tuples() {
  return HISTORICAL_3527_SITES.flatMap(([id, anchor]) =>
    ['windows', 'linux', 'macos'].map((platform) => ({ id, anchor, platform })));
}

function historical3527TupleKey({ id, anchor, platform }) {
  return JSON.stringify([id, platform, anchor]);
}

function historical3527Shrink({ baseRef, baseDocument, headDocument, diffSet,
  additions, removals, runGit, readWorkspace, existsWorkspace }) {
  if (additions.length !== 0 || baseDocument.toolchain !== '1.98.1'
      || headDocument.toolchain !== '1.98.1') return false;
  const baseById = new Map(baseDocument.entries.map((entry) => [entry.id, entry]));
  const headById = new Map(headDocument.entries.map((entry) => [entry.id, entry]));
  const exactSites = HISTORICAL_3527_SITES.every(([id, anchor]) => {
    const entry = baseById.get(id);
    return entry !== undefined && !headById.has(id)
      && Object.keys(entry.sites).length === 3
      && ['windows', 'linux', 'macos'].every((platform) =>
        entry.sites[platform]?.length === 1 && entry.sites[platform][0] === anchor);
  });
  if (!exactSites) return false; // condition 2
  const actual = removals.map(historical3527TupleKey).sort();
  const expected = historical3527Tuples().map(historical3527TupleKey)
    .sort(compareLexically);
  if (!historical3527Equal(actual, expected)) return false; // condition 3
  const selected = new Set(HISTORICAL_3527_SITES.map(([id]) => id));
  const equalMetadata = historical3527Equal(historical3527Without(baseDocument, 'entries'),
    historical3527Without(headDocument, 'entries'));
  const equalEntries = baseDocument.entries.every((entry) => selected.has(entry.id)
    || !headById.has(entry.id)
    || historical3527Equal(historical3527Without(entry, 'sites'),
      historical3527Without(headById.get(entry.id), 'sites')));
  if (!equalMetadata || !equalEntries) return false; // equality
  try {
    if (runGit(['rev-parse', baseRef + ':' + BASELINE_FILE]).trim()
        !== HISTORICAL_3527_BASELINE) return false; // baseline pin
    return HISTORICAL_3527_PINS.every(([file, pin]) => {
      if (diffSet.has(file) || !existsWorkspace(file)) return false;
      readWorkspace(file);
      return runGit(['rev-parse', baseRef + ':' + file]).trim() === pin
        && runGit(['rev-parse', 'HEAD:' + file]).trim() === pin
        && runGit(['hash-object', '--path=' + file, file]).trim() === pin;
    });
  } catch {
    return false;
  }
}

/** The `--baseline-diff` mode, in the order of phase 4 section 3. */
// An id names the file that declares the module, not the file that
// holds the function. `mod x;` items are resolved to their out-of-line files
// so a removal is credited when the pull request touched the real file.
const OUT_OF_LINE_MOD_RE = /\bmod\s+([A-Za-z_]\w*)\s*;/g;
const PATH_ATTRIBUTE_RE = /#\[\s*path\s*=\s*"([^"]+)"\s*\]/;

function stripRustComments(source) {
  return source.replace(/\/\*[\s\S]*?\*\//g, '').replace(/\/\/[^\n]*/g, '');
}

function skipSpacesBack(source, pos) {
  let i = pos;
  while (i > 0 && /\s/.test(source[i - 1])) i -= 1;
  return i;
}

function beforeVisibilityScope(source, pos) {
  if (pos < 2 || source[pos - 1] !== ')') return pos;
  const open = source.lastIndexOf('(', pos - 2);
  if (open < 0 || source.indexOf(')', open + 1) !== pos - 1) return -1;
  return skipSpacesBack(source, open);
}

function stripTrailingVisibility(source, end) {
  const afterVis = skipSpacesBack(source, end);
  if (afterVis === end) return end;
  const i = beforeVisibilityScope(source, afterVis);
  if (i < 3 || source.slice(i - 3, i) !== 'pub') return end;
  return i > 3 && /\w/.test(source[i - 4]) ? end : i - 3;
}

function findLeadingAttrStart(source, close) {
  let open = -1;
  for (let i = close - 1; i >= 1; i -= 1) {
    if (source[i] === ']') break;
    if (source[i] === '[' && source[i - 1] === '#') open = i - 1;
  }
  return open;
}

function leadingModAttributes(source, modIndex) {
  const attrEnd = stripTrailingVisibility(source, modIndex);
  let cursor = attrEnd;
  while (cursor > 2) {
    const close = skipSpacesBack(source, cursor) - 1;
    if (close < 2 || source[close] !== ']') break;
    const open = findLeadingAttrStart(source, close);
    if (open < 0) break;
    cursor = open;
  }
  return source.slice(cursor, attrEnd);
}

/** Maps each `mod x;` of `file` to the workspace file it loads. */
function outOfLineModules(file, readWorkspace, existsWorkspace) {
  let source;
  try {
    source = readWorkspace(file);
  } catch {
    return new Map();
  }
  const directory = path.posix.dirname(file);
  const ownsDirectory = ['mod.rs', 'lib.rs', 'main.rs'].includes(path.posix.basename(file));
  const moduleDirectory = ownsDirectory ? directory : file.slice(0, -'.rs'.length);
  const children = new Map();
  const cleaned = stripRustComments(source);
  for (const match of cleaned.matchAll(OUT_OF_LINE_MOD_RE)) {
    const name = match[1];
    const pathAttribute = PATH_ATTRIBUTE_RE.exec(leadingModAttributes(cleaned, match.index));
    const candidates = pathAttribute
      ? [path.posix.normalize(path.posix.join(directory, pathAttribute[1]))]
      : [`${moduleDirectory}/${name}.rs`, `${moduleDirectory}/${name}/mod.rs`];
    const found = candidates.find((candidate) => existsWorkspace(candidate));
    if (found !== undefined) children.set(name, found);
  }
  return children;
}

/** The id's file plus every out-of-line module file that may hold its function. */
function sourceFilesOfId(id, readWorkspace, existsWorkspace) {
  const file = filePathOfId(id);
  const segments = id.split('::').slice(1);
  let current = file;
  let resolved = true;
  for (const segment of segments) {
    if (!segment.startsWith('mod:')) break;
    const child = outOfLineModules(current, readWorkspace, existsWorkspace)
      .get(segment.slice('mod:'.length));
    if (child === undefined) {
      resolved = false;
      break;
    }
    current = child;
  }
  const files = new Set([file, current]);
  if (!resolved) return files;
  const pending = [current];
  while (pending.length > 0) {
    const next = pending.pop();
    for (const child of outOfLineModules(next, readWorkspace, existsWorkspace).values()) {
      if (files.has(child)) continue;
      files.add(child);
      pending.push(child);
    }
  }
  return files;
}

/**
 * Step 1 of `--baseline-diff`: the base ref may predate the baseline. That is adoption,
 * but only when git itself says the path is missing: any other read failure is CONFIG.
 */
function readBaseBaselineText(runGit, baseRef) {
  try {
    return runGit(['show', `${baseRef}:${BASELINE_FILE}`]);
  } catch (error) {
    if (!(error instanceof GitError) || error.notFound !== true) {
      const reason = error instanceof Error ? error.message : String(error);
      throw new ConfigError(`cannot read ${BASELINE_FILE} from ${baseRef}: ${reason}`);
    }
  }
  return null;
}

/** Step 2: the head document (null when absent), validated before the base is trusted. */
function readHeadBaselineDocument(readWorkspace) {
  let headText = null;
  try {
    headText = readWorkspace(BASELINE_FILE);
  } catch {
    headText = null;
  }
  return headText === null ? null : parseBaselineDocument(headText, BASELINE_FILE);
}

/** The sorted union of the platforms either side's entry carries. */
function entryPlatforms(baseEntry, headEntry) {
  return [
    ...new Set([
      ...(baseEntry === undefined ? [] : Object.keys(baseEntry.sites)),
      ...(headEntry === undefined ? [] : Object.keys(headEntry.sites)),
    ]),
  ].sort(compareLexically);
}

/** One (id, platform): head anchors beyond the base are additions, the rest removals. */
function diffPlatformAnchors(key, baseAnchors, headAnchors, additions, removals) {
  const { id, platform } = key;
  const remaining = anchorCounts(baseAnchors);
  for (const anchor of headAnchors ?? []) {
    const count = remaining.get(anchor) ?? 0;
    if (count === 0) additions.push({ id, platform, anchor });
    else remaining.set(anchor, count - 1);
  }
  for (const [anchor, count] of remaining) {
    if (count > 0) removals.push({ id, platform, anchor });
  }
}

/** Step 3: anchor multisets per (id, platform); the array length is never the test. */
function diffBaselineAnchors(baseDocument, headDocument) {
  const additions = [];
  const removals = [];
  const baseById = new Map(baseDocument.entries.map((entry) => [entry.id, entry]));
  const headById = new Map(headDocument.entries.map((entry) => [entry.id, entry]));
  const ids = [...new Set([...baseById.keys(), ...headById.keys()])].sort(compareLexically);
  for (const id of ids) {
    const baseEntry = baseById.get(id);
    const headEntry = headById.get(id);
    for (const platform of entryPlatforms(baseEntry, headEntry)) {
      diffPlatformAnchors({ id, platform }, baseEntry?.sites[platform],
        headEntry?.sites[platform], additions, removals);
    }
  }
  return { additions, removals };
}

/** The names `git diff --name-only <base>...HEAD` reports. */
function readDiffNames(runGit, baseRef) {
  try {
    return runGit(['diff', '--name-only', `${baseRef}...HEAD`])
      .split('\n')
      .map((name) => name.trim())
      .filter((name) => name !== '');
  } catch (error) {
    const reason = error instanceof Error ? error.message : String(error);
    throw new ConfigError(`cannot read git diff against ${baseRef}: ${reason}`);
  }
}

/** Step 5: any addition fails; the ratchet may only shrink. */
function reportBaselineGrowth(additions, stderr) {
  for (const addition of additions) {
    stderr(
      `Baseline grew without a toolchain refresh: ${addition.id}#${addition.anchor} `
        + `(${addition.platform})`,
    );
  }
  stderr(GROW_REMEDIAL);
  return 1;
}

/** Step 6's filter: a removal is blocked unless pinned, its file gone, or a source touched. */
function isRemovalBlocked(removal, proof) {
  const { historical, historical3527, historical3527Keys, diffSet } = proof;
  if (historical3527 && historical3527Keys.has(historical3527TupleKey(removal))) return false;
  if (historical && removal.id === HISTORICAL_3319_ID) return false;
  const file = filePathOfId(removal.id);
  if (!proof.existsWorkspace(file)) return false;
  const sources = sourceFilesOfId(removal.id, proof.readWorkspace, proof.existsWorkspace);
  return ![...sources].some((source) => diffSet.has(source));
}

/** Step 7: every accepted shrink is printed for the record. */
function printAcceptedRemovals(removals, proof, stdout) {
  const { historical, historical3527, historical3527Keys } = proof;
  for (const removal of removals) {
    if (historical3527 && historical3527Keys.has(historical3527TupleKey(removal))) {
      stdout('historical-cleanup#3527: '
        + `${removal.id}#${removal.anchor} (${removal.platform})`);
    }
    if (historical && removal.id === HISTORICAL_3319_ID) {
      stdout(`historical-cleanup#3319: ${removal.id}#${removal.anchor} (${removal.platform})`);
    }
    stdout(`baseline removal accepted: ${removal.id}#${removal.anchor} (${removal.platform})`);
  }
}

export function runBaselineDiff(options, io = {}) {
  const baseRef = options.baseRef;
  const stdout = io.stdout ?? ((text) => console.log(text));
  const stderr = io.stderr ?? ((text) => console.error(text));
  const runGit = io.runGit ?? defaultRunGit;
  const readWorkspace =
    io.readWorkspace ?? ((file) => fs.readFileSync(path.join(ROOT, file), 'utf8'));
  const existsWorkspace =
    io.existsWorkspace ?? ((file) => fs.existsSync(path.join(ROOT, file)));

  // 1 and 2. Base text (null: adoption), then the head document.
  const baseText = readBaseBaselineText(runGit, baseRef);
  const headDocument = readHeadBaselineDocument(readWorkspace);
  if (baseText === null) {
    stdout(`ADOPTION: no baseline in ${baseRef}; this pull request introduces it`);
    return 0;
  }
  const baseDocument = parseBaselineDocument(baseText, `${BASELINE_FILE} in ${baseRef}`);
  if (headDocument === null) {
    throw new ConfigError(`${BASELINE_FILE} is missing from the head while ${baseRef} carries one`);
  }

  // 3. Anchor multisets per (id, platform).
  const { additions, removals } = diffBaselineAnchors(baseDocument, headDocument);

  // 4. A toolchain refresh exempts growth, but only with no `.rs` change and a
  // strictly higher version.
  const diffNames = readDiffNames(runGit, baseRef);
  const diffSet = new Set(diffNames);
  const rustTouched = diffNames.some((name) => name.endsWith('.rs'));
  if (!rustTouched && compareToolchainVersions(baseDocument.toolchain,
    headDocument.toolchain) > 0) {
    stdout(
      `TOOLCHAIN REFRESH: ${baseDocument.toolchain} -> ${headDocument.toolchain} `
        + `(${additions.length} additions, ${removals.length} removals)`,
    );
    return 0;
  }

  // 5. Any addition fails.
  if (additions.length > 0) return reportBaselineGrowth(additions, stderr);

  // 6. Ordinary removals need touched/gone proof; one case has exact historical pins.
  const historical = historical3319Shrink({ baseRef, baseDocument, headDocument, diffSet,
    additions, removals, runGit, readWorkspace, existsWorkspace });
  const historical3527 = historical3527Shrink({ baseRef, baseDocument, headDocument, diffSet,
    additions, removals, runGit, readWorkspace, existsWorkspace });
  const historical3527Keys = new Set(historical3527Tuples().map(historical3527TupleKey));
  const proof = { historical, historical3527, historical3527Keys, diffSet, readWorkspace,
    existsWorkspace };
  const blocked = removals.filter((removal) => isRemovalBlocked(removal, proof));
  if (blocked.length > 0) {
    for (const removal of blocked) {
      stderr(`Baseline entry removed without touching its file: ${removal.id}`
        + `#${removal.anchor} (${removal.platform})`);
    }
    stderr(REMOVE_REMEDIAL);
    return 1;
  }

  // 7. Every accepted shrink is printed for the record.
  printAcceptedRemovals(removals, proof, stdout);
  return 0;
}

// ---------------------------------------------------------------------------
// The three-platform merge (phase 4)
//
// `--merge` reads exactly three `--emit` documents, requires one of each
// platform, requires agreement on `commit` and `rustcVersion`, and unions the
// per-platform anchor arrays by id. It never reads an existing baseline, so a
// merge cannot inherit a stale entry.
// ---------------------------------------------------------------------------

/** Reads and validates the root clippy.toml, returning its threshold. */
function readThresholdFromClippyToml(readWorkspaceBytes) {
  let bytes;
  try {
    bytes = readWorkspaceBytes('clippy.toml');
  } catch (error) {
    const reason = error instanceof Error ? error.message : String(error);
    throw new ConfigError(`cannot read root clippy.toml: ${reason}`);
  }
  let text;
  try {
    text = new TextDecoder('utf-8', { fatal: true }).decode(bytes);
  } catch {
    throw new ConfigError('root clippy.toml is not valid UTF-8');
  }
  const problem = validateRootClippyToml(text);
  if (problem !== null) throw new ConfigError(problem.message);
  const match = /cognitive-complexity-threshold\s*=\s*(\d+)/.exec(text);
  if (match === null) {
    throw new ConfigError('root clippy.toml must assign cognitive-complexity-threshold');
  }
  return Number(match[1]);
}

/** One `--merge` input: read, parsed, an object with a known platform. */
function readMergeInput(file, readInputText) {
  let text;
  try {
    text = readInputText(file);
  } catch (error) {
    const reason = error instanceof Error ? error.message : String(error);
    throw new ConfigError(`cannot read ${file}: ${reason}`);
  }
  let document;
  try {
    document = JSON.parse(text);
  } catch {
    throw new ConfigError(`${file} is not valid JSON`);
  }
  if (document === null || typeof document !== 'object' || Array.isArray(document)) {
    throw new ConfigError(`${file} must be a JSON object`);
  }
  if (!PLATFORMS.has(document.platform)) {
    throw new ConfigError(
      `${file} platform must be windows, linux or macos, got ${JSON.stringify(document.platform)}`,
    );
  }
  return document;
}

/** The three inputs by platform; one of each, in input order. */
function readMergeInputs(files, readInputText) {
  if (files.length !== 3) {
    throw new ConfigError(`--merge requires exactly three inputs, got ${files.length}`);
  }
  const byPlatform = new Map();
  for (const file of files) {
    const document = readMergeInput(file, readInputText);
    const platform = document.platform;
    if (byPlatform.has(platform)) throw new ConfigError(`--merge has two ${platform} inputs`);
    byPlatform.set(platform, document);
  }
  return byPlatform;
}

/** Every input agrees with the first on `commit` and `rustcVersion`; returns the first. */
function checkMergeAgreement(byPlatform) {
  const first = byPlatform.values().next().value;
  for (const [platform, document] of byPlatform) {
    if (document.commit !== first.commit) {
      throw new ConfigError(
        `--merge inputs must agree on commit: ${JSON.stringify(first.commit)} `
          + `versus ${JSON.stringify(document.commit)} (${platform})`,
      );
    }
    if (document.rustcVersion !== first.rustcVersion) {
      throw new ConfigError(
        `--merge inputs must agree on rustcVersion: ${JSON.stringify(first.rustcVersion)} `
          + `versus ${JSON.stringify(document.rustcVersion)} (${platform})`,
      );
    }
  }
  return first;
}

/** One emission entry: an object with a non-empty id and an array of hex anchors. */
function validateEmissionEntry(platform, entry) {
  if (entry === null || typeof entry !== 'object' || Array.isArray(entry)) {
    throw new ConfigError(`${platform} emission entries must be objects`);
  }
  if (typeof entry.id !== 'string' || entry.id === '') {
    throw new ConfigError(`${platform} emission entry id must be a non-empty string`);
  }
  if (!Array.isArray(entry.anchors)) {
    throw new ConfigError(`${platform} emission entry ${entry.id} anchors must be an array`);
  }
  for (const anchor of entry.anchors) {
    if (typeof anchor !== 'string' || !ANCHOR_RE.test(anchor)) {
      throw new ConfigError(
        `${platform} emission entry ${entry.id} anchor ${JSON.stringify(anchor)} `
          + 'must be 12 lowercase hex characters',
      );
    }
  }
}

/** The per-platform anchor arrays unioned by id, entries sorted by id. */
function mergeEmissions(byPlatform) {
  const merged = new Map();
  for (const platform of PLATFORMS) {
    const document = byPlatform.get(platform);
    if (!Array.isArray(document.entries)) {
      throw new ConfigError(`${platform} emission entries must be an array`);
    }
    for (const entry of document.entries) {
      validateEmissionEntry(platform, entry);
      if (!merged.has(entry.id)) merged.set(entry.id, { id: entry.id, sites: {} });
      merged.get(entry.id).sites[platform] = [...entry.anchors].sort(compareLexically);
    }
  }
  return [...merged.values()].sort((left, right) =>
    compareLexically(left.id, right.id));
}

/** The `--merge` mode, in the order of phase 4 section 4. */
export function runMerge(options, io = {}) {
  const readInputText = io.readInputText ?? ((file) => fs.readFileSync(file, 'utf8'));
  const readWorkspaceBytes =
    io.readWorkspaceBytes ?? ((file) => fs.readFileSync(path.join(ROOT, file)));
  const writeText = io.writeText ?? ((file, text) => fs.writeFileSync(file, text));
  const now = io.now ?? (() => new Date());

  const byPlatform = readMergeInputs(options.mergeFiles, readInputText);
  const first = checkMergeAgreement(byPlatform);
  const threshold = readThresholdFromClippyToml(readWorkspaceBytes);
  const entries = mergeEmissions(byPlatform);
  const document = {
    version: 1,
    issue: 2234,
    threshold,
    toolchain: first.rustcVersion,
    capturedFrom: first.commit,
    capturedAt: now().toISOString(),
    entries,
  };
  try {
    writeText(options.out, `${JSON.stringify(document, null, 2)}\n`);
  } catch (error) {
    const reason = error instanceof Error ? error.message : String(error);
    throw new ConfigError(`cannot write ${options.out}: ${reason}`);
  }
  return 0;
}

// ---------------------------------------------------------------------------
// The probe classifier (phase 4)
//
// Integrity is decided first, whatever `--probe-exit` says: a missing, empty,
// unparseable or non-terminal capture is STOP. Only then does the histogram of
// `message.level == "error"` codes decide SHAPE_A, SHAPE_B or STOP.
// ---------------------------------------------------------------------------

const RUSTC_HISTOGRAM_KEY = '<rustc>';
const RUSTC_CODE_RE = /^E\d{4}$/;

/** Integrity first: why the probe capture is STOP (null when complete); fills `records`. */
function probeStopReason(probeFile, captureText, records) {
  if (captureText === null) return `cannot read ${probeFile}`;
  if (captureText.length === 0) return `${probeFile} is empty`;
  const parseError = parseCaptureLines(captureText, records);
  if (parseError !== null) {
    return `${probeFile} has a line starting with '{' that does not parse: `
      + JSON.stringify(parseError.slice(0, 120));
  }
  if (records.at(-1)?.reason !== 'build-finished') {
    return `${probeFile} has no terminal build-finished record`;
  }
  return null;
}

/** The count of `error` messages per lint code, rustc's own codes under `<rustc>`. */
function probeHistogram(records) {
  const histogram = new Map();
  for (const record of records) {
    if (record?.message?.level !== 'error') continue;
    const code = record.message.code;
    const key =
      code === null || code === undefined || typeof code.code !== 'string' ||
        RUSTC_CODE_RE.test(code.code)
        ? RUSTC_HISTOGRAM_KEY
        : code.code;
    histogram.set(key, (histogram.get(key) ?? 0) + 1);
  }
  return histogram;
}

/** The `--classify-probe` mode, in the order of phase 4 section 5. */
export function runClassifyProbe(options, io = {}) {
  const stdout = io.stdout ?? ((text) => console.log(text));
  const readCaptureText = io.readCaptureText ?? ((file) => fs.readFileSync(file, 'utf8'));

  let captureText = null;
  try {
    captureText = readCaptureText(options.probeFile);
  } catch {
    captureText = null;
  }
  const records = [];
  const stopReason = probeStopReason(options.probeFile, captureText, records);
  const histogram = probeHistogram(records);
  const keys = [...histogram.keys()].sort(compareLexically);
  for (const key of keys) stdout(`${key} ${histogram.get(key)}`);

  if (stopReason !== null) {
    stdout(`STOP: ${stopReason}`);
    return 1;
  }
  return probeVerdict(records.at(-1).success, options.probeExit, histogram, keys, stdout);
}

/** The shape (or STOP) of a complete probe capture, from its exit and histogram. */
function probeVerdict(success, exit, histogram, keys, stdout) {
  if (exit === 0 && success === false) {
    stdout('STOP: --probe-exit 0 disagrees with build-finished success false');
    return 1;
  }
  if (exit === 0 && success === true) {
    stdout('SHAPE_A');
    return 0;
  }
  if (histogram.size > 0 && keys.every((key) => key === COGNITIVE_CODE)) {
    stdout('SHAPE_A');
    return 0;
  }
  if (histogram.size > 0 && !histogram.has(RUSTC_HISTOGRAM_KEY)) {
    stdout('SHAPE_B');
    return 0;
  }
  if (histogram.has(RUSTC_HISTOGRAM_KEY)) {
    stdout(
      'STOP: the histogram carries a <rustc> key; a workspace member does not compile on macOS');
    return 1;
  }
  if (exit !== 0 && histogram.size === 0) {
    stdout(`STOP: non-zero exit ${exit} with an empty histogram`);
    return 1;
  }
  stdout(`STOP: probe exit ${exit} with build-finished success ${JSON.stringify(success)}`);
  return 1;
}

// ---------------------------------------------------------------------------
// In-memory self-test
// ---------------------------------------------------------------------------

function fixtureIo({ tree = {}, sources = {}, bytes = {} }) {
  return {
    listDir: (dir) => tree[dir] ?? [],
    readSource: (file) => {
      if (!(file in sources)) throw new Error(`fixture is missing source for ${file}`);
      return sources[file];
    },
    readBytes: (file) => {
      if (file in bytes) return bytes[file];
      if (file in sources) return Buffer.from(sources[file], 'utf8');
      throw new Error(`fixture is missing bytes for ${file}`);
    },
  };
}

function runFixture(files, sources = {}, bytes = {}) {
  const io = fixtureIo({ sources, bytes });
  return scanSources({ files, readSource: io.readSource, readBytes: io.readBytes });
}

function expectHit(hits, rule, file, line) {
  const found = hits.some((hit) => hit.rule === rule && hit.file === file && hit.line === line);
  if (!found) {
    const locationSuffix = line === null ? '' : ':' + line;
    throw new Error(
      `expected ${rule} at ${file}${locationSuffix}, got ${JSON.stringify(hits)}`);
  }
}

function expectNoHits(hits) {
  if (hits.length !== 0) {
    throw new Error(`expected no hits, got ${JSON.stringify(hits)}`);
  }
}

function expectExit(argv, expected, io) {
  const code = main(argv, io);
  if (code !== expected) {
    throw new Error(`expected exit ${expected} for ${JSON.stringify(argv)}, got ${code}`);
  }
}

function fixtureReader(sources) {
  return (file) => {
    if (!(file in sources)) throw new Error(`fixture is missing source for ${file}`);
    return sources[file];
  };
}

/** The 1-based (line, column) of the `occurrence`-th `needle`, line first. */
function sourceSite(source, needle, occurrence = 1) {
  let index = -1;
  for (let seen = 0; seen < occurrence; seen += 1) {
    index = source.indexOf(needle, index + 1);
    if (index === -1) throw new Error(`fixture is missing ${JSON.stringify(needle)}`);
  }
  let line = 1;
  let lineStart = 0;
  for (let cursor = 0; cursor < index; cursor += 1) {
    if (source[cursor] === '\n') {
      line += 1;
      lineStart = cursor + 1;
    }
  }
  let column = 1;
  let offset = lineStart;
  while (offset < index) {
    const codePoint = source.codePointAt(offset);
    offset += codePoint > 0xffff ? 2 : 1;
    column += 1;
  }
  return { line, column };
}

/**
 * One in-memory fixture: a file path, its source and a reader over it. A new
 * fixture gets a fresh reader, so the lexer cache never leaks between cases.
 */
function fixture(file, source) {
  return { file, source, reader: fixtureReader({ [file]: source }) };
}

function idAt(fix, needle, sliceText, occurrence = 1) {
  const site = sourceSite(fix.source, needle, occurrence);
  return idFor(fix.file, site.line, site.column, sliceText, fix.reader);
}

function containerAtNeedle(fix, needle, occurrence = 1) {
  const site = sourceSite(fix.source, needle, occurrence);
  return containerAt(fix.file, site.line, site.column, fix.reader);
}

function anchorAt(fix, needle, occurrence = 1) {
  const site = sourceSite(fix.source, needle, occurrence);
  return anchorFor(fix.file, site.line, site.column, fix.reader);
}

function expectEqual(actual, expected, label) {
  if (actual !== expected) throw new Error(`${label}: expected ${expected}, got ${actual}`);
}

function expectDifferent(left, right, label) {
  if (left === right) throw new Error(`${label}: expected two different values, got ${left}`);
}

// Phase 3 capture fixtures. Every read, the environment and the emission write
// are injectable, so the self-test exercises main() itself over the same
// in-memory tree a real capture uses.
const CAPTURE_FILE = 'capture.jsonl';
const TEST_WORKSPACE_ROOT = 'C:/ws';

function jsonl(...records) {
  return `${records.map((record) => JSON.stringify(record)).join('\n')}\n`;
}

function buildFinished(success = true) {
  return { reason: 'build-finished', success };
}

function messageRecord({
  file,
  line,
  column,
  slice,
  message,
  code,
  level = 'error',
  rendered,
  endLine,
  endColumn,
  text,
}) {
  const spanText = text ?? slice;
  return {
    reason: 'compiler-message',
    target: { name: 'app', kind: ['lib'], src_path: file },
    message: {
      rendered: rendered ?? `error: ${message}\n  --> ${file}:${line}:${column}\n`,
      level,
      message,
      code: code === undefined ? null : { code, explanation: null },
      spans: [
        {
          file_name: file,
          line_start: line,
          line_end: endLine ?? line,
          column_start: column,
          column_end: endColumn ?? column + (spanText === undefined ? 1 : spanText.length),
          is_primary: true,
          text:
            spanText === undefined
              ? []
              : [
                  {
                    text: spanText,
                    highlight_start: 1,
                    highlight_end: spanText.length + 1,
                  },
                ],
        },
      ],
    },
  };
}

function cognitiveRecord({ message = 'the function has a cognitive complexity of (31/25)',
  ...rest }) {
  return messageRecord({ ...rest, message, code: COGNITIVE_CODE });
}

function baselineJson(entries, overrides = {}) {
  return JSON.stringify({
    version: 1,
    issue: 2234,
    threshold: 25,
    toolchain: '1.97.1',
    capturedFrom: 'deadbeefdeadbeefdeadbeefdeadbeefdeadbeef',
    capturedAt: '2026-01-01T00:00:00Z',
    entries,
    ...overrides,
  });
}

function otherAnchor(...exclude) {
  for (const digit of '0123456789abcdef') {
    const candidate = digit.repeat(12);
    if (!exclude.includes(candidate)) return candidate;
  }
  throw new Error('no unused anchor candidate');
}

function captureFixture({ capture = '', workspace = {}, env = {} } = {}) {
  const captureFiles = { [CAPTURE_FILE]: capture };
  const stdoutLines = [];
  const stderrLines = [];
  const writes = new Map();
  const reader = (file) => {
    if (!(file in workspace)) {
      const error = new Error(`ENOENT: no such file in the fixture workspace: ${file}`);
      error.code = 'ENOENT';
      throw error;
    }
    return workspace[file];
  };
  const io = {
    stdout: (text) => stdoutLines.push(text),
    stderr: (text) => stderrLines.push(text),
    getEnv: (name) => env[name],
    readCaptureText: (file) => {
      if (!(file in captureFiles)) {
        const error = new Error(`ENOENT: no such capture: ${file}`);
        error.code = 'ENOENT';
        throw error;
      }
      return captureFiles[file];
    },
    readWorkspace: reader,
    readWorkspaceBytes: (file) => Buffer.from(reader(file), 'utf8'),
    existsWorkspace: (file) => file in workspace,
    writeText: (file, text) => writes.set(file, text),
  };
  const baseArgs = [
    '--capture',
    CAPTURE_FILE,
    '--clippy-exit',
    '0',
    '--platform',
    'windows',
    '--rustc-version',
    '1.97.1',
    '--workspace-root',
    TEST_WORKSPACE_ROOT,
  ];
  return {
    workspace,
    reader,
    state: { stdout: stdoutLines, stderr: stderrLines, writes },
    run: (extra = []) => main([...baseArgs, ...extra], io),
  };
}

/** Two observed sites in one file. Callers add the baseline to the returned `workspace`. */
function twoSitesFixture(file) {
  const first = sourceSite(TWO_SITES_SOURCE, 'm(&self)');
  const second = sourceSite(TWO_SITES_SOURCE, 'm(&self, x: u32)');
  const workspace = { [file]: TWO_SITES_SOURCE, 'clippy.toml': PINNED_CLIPPY_TOML };
  const fixture = captureFixture({
    capture: jsonl(
      cognitiveRecord({ file, line: first.line, column: first.column, slice: 'm' }),
      cognitiveRecord({ file, line: second.line, column: second.column, slice: 'm' }),
      buildFinished(),
    ),
    workspace,
  });
  return { first, second, workspace, fixture };
}

function stderrText(fixture) {
  return fixture.state.stderr.join('\n');
}

function findingLines(fixture, kind) {
  const marker = kind === 'NEW' ? 'NEW cognitive complexity above 25:' : 'STALE baseline entry:';
  return fixture.state.stderr.filter((line) => line.includes(marker));
}

const HEAVY_SOURCE = 'fn heavy() {\n    if a { }\n}\n';
const TWO_SITES_SOURCE =
  'impl A {\n    fn m(&self) { if x {} }\n    fn m(&self, x: u32) { if y {} }\n}\n';

// The four comments and pinned assignment of the phase-1 root clippy.toml.
const PINNED_CLIPPY_TOML = [
  "# Pinned for #2234 so a future change of Clippy's default cannot move the gate.",
  '# scripts/check-cognitive-complexity.mjs asserts this exact line and asserts that',
  '# every diagnostic it reads carries 25 as its denominator.',
  '# See docs/quality/cognitive-complexity-gate.md (added in phase 8).',
  'cognitive-complexity-threshold = 25',
  '',
].join('\n');

// The exact bytes of the allowlisted root .cargo/config.toml.
const ALLOWED_CARGO_CONFIG = '[build]\njobs = 4\n';

// The eight real target_os = "macos" forms of
// crates/session-bridge/src/bin/agentscommander-api-helper.rs, copied verbatim.
const MACOS_FORMS = [
  '#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]',
  '    #[cfg(any(target_os = "linux", target_os = "macos"))]',
  '    #[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]',
  '    #[cfg(any(target_os = "linux", target_os = "macos"))]',
  '    #[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]',
  '#[cfg(any(target_os = "linux", target_os = "macos"))]',
  '        if cfg!(target_os = "macos") {',
  '#[cfg(all(test, unix, not(any(target_os = "linux", target_os = "macos"))))]',
].join('\n');

// Phase 4 fixtures: git is injected for the ratchet, the emission files for the
// merge and the probe capture for the classifier. All three modes run through
// main(), so the self-test exercises the same dispatch a real run uses.

const A12 = 'a'.repeat(12);
const B12 = 'b'.repeat(12);
const C12 = 'c'.repeat(12);
const MERGE_COMMIT = '0123456789abcdef0123456789abcdef01234567';
const MERGE_TOOLCHAIN = '1.97.1';
const PROBE_FILE = 'probe.jsonl';

function stdoutText(fixture) {
  return fixture.state.stdout.join('\n');
}

/** The fixture's first answer to `git rev-parse` / `git hash-object`. */
function fixture3527Blob(args, historical3527) {
  let position = 'workspace';
  if (args[0] !== 'hash-object') {
    position = args[1].startsWith('HEAD:') ? 'head' : 'base';
  }
  const file = args[0] === 'hash-object' ? args[2] : args[1].slice(args[1].indexOf(':') + 1);
  if (historical3527.gitFailure === file + ':' + position) throw new GitError('failure', false);
  const override = historical3527.blobs?.[file + ':' + position];
  if (override !== undefined) return override;
  if (file === BASELINE_FILE) return HISTORICAL_3527_BASELINE;
  return HISTORICAL_3527_PINS.find(([name]) => name === file)?.[1] ?? '';
}

/** The fixture's second answer to `git rev-parse` / `git hash-object`. */
function fixture3319Blob(args, historical, baseRef) {
  if (historical === null) throw new Error('unexpected historical Git invocation');
  if (historical.gitError) throw new GitError('historical Git failure', false);
  let key = 'workspaceBlob';
  if (args[0] !== 'hash-object') {
    if (args[1] === baseRef + ':' + BASELINE_FILE) key = 'baselineBlob';
    else key = args[1].startsWith('HEAD:') ? 'headBlob' : 'baseBlob';
  }
  return historical[key] ?? (key === 'baselineBlob'
    ? HISTORICAL_3319_BASELINE : HISTORICAL_3319_SOURCE);
}

/** Case 3527's per-entry guards: identity, per-platform sites and retained entries. */
function run3527EntryGuards(run, fixture, index) {
  const { base, head, entries, paths } = fixture;
  const clone = (value) => structuredClone(value);
  const id = entries[index].id;
  const change = (mutate) => { const value = clone(base);
    mutate(value.entries.find((e) => e.id === id)); return value; };
  const file = filePathOfId(id);
  run('3527 id ' + index, { before: change((e) => { e.id += '_other'; }),
    working: [...paths, file] });
  for (const platform of ['windows', 'linux', 'macos']) {
    run('3527 anchor ' + index + platform, { before: change((e) => {
      e.sites[platform] = [otherAnchor(e.sites[platform][0])];
    }) });
    run('3527 duplicate ' + index + platform, { before: change((e) => {
      e.sites[platform].push(e.sites[platform][0]);
    }) });
    run('3527 missing site ' + index + platform, { before: change((e) => {
      delete e.sites[platform];
    }) });
    run('3527 partial ' + index + platform, { after: { ...clone(head),
      entries: [...clone(head.entries), { id,
        sites: { [platform]: entries[index].sites[platform] } }]
        .sort((a, b) => a.id < b.id ? -1 : 1) } });
  }
  run('3527 platform substitution ' + index, { before: change((e) => {
    delete e.sites.macos;
  }) });
  run('3527 bad platform ' + index, { kind: 'config', before: change((e) => {
    e.sites.other = [A12];
  }) });
  const missing = clone(base);
  missing.entries = missing.entries.filter((e) => e.id !== id);
  run('3527 missing identity ' + index, { before: missing });
  const retained = clone(head);
  retained.entries.push(clone(entries[index]));
  retained.entries.sort((a, b) => a.id < b.id ? -1 : 1);
  run('3527 retained identity ' + index, { after: retained });
}

/** Case 3527's equality guard: one optional-field operation at one level. */
function run3527Equality(run, fixture, level, operation) {
  const { base, head, extra } = fixture;
  const before = structuredClone(base);
  const after = structuredClone(head);
  const left = level === 'metadata' ? before
    : before.entries.find((e) => e.id === extra.id);
  const right = level === 'metadata' ? after : after.entries[0];
  left.optional = { nested: [1, 2] };
  right.optional = { nested: [1, 2] };
  if (operation === 'changed') right.optional.nested.reverse();
  if (operation === 'deleted') delete right.optional;
  if (operation === 'added') delete left.optional;
  run('3527 equality ' + level + ' ' + operation, { before, after });
}

/** Case 3527's evidence for a denied run: the kind's attribution or message. */
function expect3527Denial(fixture, name, denial) {
  const { kind, removals, tupleText, sameLines, working, diff } = denial;
  if (kind === 'ordinary') {
    const prefix = 'baseline removal accepted: ';
    sameLines(fixture.state.stdout.filter((line) => line.startsWith(prefix))
      .map((line) => line.slice(prefix.length)), removals.map(tupleText),
    name + ' ordinary attribution');
  }
  if (kind === 'config') {
    if (!stderrText(fixture).includes('CONFIG')) throw new Error(name + ' missing CONFIG');
  } else if (kind === 'growth') {
    if (!stderrText(fixture).includes('Baseline grew')) throw new Error(name + ' growth');
  } else if (kind === 'blocked') {
    const prefix = 'Baseline entry removed without touching its file: ';
    const blocked = fixture.state.stderr.filter((line) => line.startsWith(prefix))
      .map((line) => line.slice(prefix.length));
    sameLines(blocked, removals.filter(({ id }) => {
      const file = filePathOfId(id);
      return working.includes(file) && !diff.includes(file);
    }).map(tupleText), name + ' blocked tuples');
  }
}

function baselineDiffFixture({
  base = null,
  head = null,
  diffPaths = [],
  baseRef = 'origin/main',
  showFailure = null,
  workingFiles = [],
  historical = null,
  historical3527 = null,
  sources = {},
} = {}) {
  const stdoutLines = [];
  const stderrLines = [];
  const working = new Set(workingFiles);
  const runGit = (args) => {
    const blobQuery = args[0] === 'rev-parse' || args[0] === 'hash-object';
    if (historical3527 !== null && blobQuery) return fixture3527Blob(args, historical3527);
    if (blobQuery) return fixture3319Blob(args, historical, baseRef);
    if (args[0] === 'show') {
      if (showFailure !== null) throw showFailure;
      if (base === null) {
        throw new GitError(`fatal: path '${BASELINE_FILE}' does not exist in '${baseRef}'`, true);
      }
      return base;
    }
    if (args[0] === 'diff' && args[1] === '--name-only') return diffPaths.join('\n');
    throw new Error(`unexpected git invocation: ${args.join(' ')}`);
  };
  const io = {
    stdout: (text) => stdoutLines.push(text),
    stderr: (text) => stderrLines.push(text),
    runGit,
    readWorkspace: (file) => {
      if (file === BASELINE_FILE && head !== null) return head;
      if (Object.hasOwn(sources, file)) return sources[file];
      if (historical3527 !== null && HISTORICAL_3527_PINS.some(([name]) => name === file)) {
        if (historical3527.readFailure === file) throw new Error('source unreadable');
        return 'unchanged historical source';
      }
      if (file === HISTORICAL_3319_FILE && historical !== null) {
        if (historical.readError) throw new Error('historical source read failure');
        return 'unchanged historical source';
      }
      const error = new Error(`ENOENT: no such baseline in the fixture head: ${file}`);
      error.code = 'ENOENT';
      throw error;
    },
    existsWorkspace: (file) => working.has(file),
  };
  return {
    state: { stdout: stdoutLines, stderr: stderrLines },
    run: () => main(['--baseline-diff', '--base-ref', baseRef], io),
  };
}

function emissionDocument({
  platform,
  entries,
  commit = MERGE_COMMIT,
  rustcVersion = MERGE_TOOLCHAIN,
}) {
  return JSON.stringify({ platform, commit, rustcVersion, entries }, null, 2);
}

function mergeFixture({ files = {}, clippy = PINNED_CLIPPY_TOML,
  now = '2026-03-04T05:06:07Z' } = {}) {
  const stdoutLines = [];
  const stderrLines = [];
  const writes = new Map();
  const io = {
    stdout: (text) => stdoutLines.push(text),
    stderr: (text) => stderrLines.push(text),
    readInputText: (file) => {
      if (file in files) return files[file];
      const error = new Error(`ENOENT: no such input: ${file}`);
      error.code = 'ENOENT';
      throw error;
    },
    readWorkspaceBytes: (file) => {
      if (file === 'clippy.toml') return Buffer.from(clippy, 'utf8');
      const error = new Error(`ENOENT: no such workspace file: ${file}`);
      error.code = 'ENOENT';
      throw error;
    },
    writeText: (file, text) => writes.set(file, text),
    now: () => new Date(now),
  };
  return {
    state: { stdout: stdoutLines, stderr: stderrLines, writes },
    run: (inputs) => main(['--merge', ...inputs, '--out', 'merged.baseline.json'], io),
  };
}

function probeFixture({ capture = '' } = {}) {
  const stdoutLines = [];
  const stderrLines = [];
  const io = {
    stdout: (text) => stdoutLines.push(text),
    stderr: (text) => stderrLines.push(text),
    getEnv: () => undefined,
    readCaptureText: (file) => {
      if (file !== PROBE_FILE) {
        const error = new Error(`ENOENT: no such capture: ${file}`);
        error.code = 'ENOENT';
        throw error;
      }
      return capture;
    },
  };
  return {
    state: { stdout: stdoutLines, stderr: stderrLines },
    run: (probeExit) => main(['--classify-probe', PROBE_FILE, '--probe-exit', String(probeExit)],
      io),
  };
}

function probeRecord({ code, level = 'error' } = {}) {
  return messageRecord({
    file: 'src/a.rs',
    line: 1,
    column: 1,
    slice: 'heavy',
    message: 'probe diagnostic',
    level,
    code,
  });
}

function expectProbe({ capture, probeExit, expected, histogram = [] }) {
  const fixture = probeFixture({ capture });
  const code = fixture.run(probeExit);
  const expectedExit = expected === 'STOP' ? 1 : 0;
  if (code !== expectedExit) {
    throw new Error(
      `expected ${expected} (exit ${expectedExit}) for probe exit ${probeExit}, got exit ${code}: ${JSON.stringify(fixture.state.stdout)}`,
    );
  }
  const lines = fixture.state.stdout;
  if (!lines.some((line) => line === expected || line.startsWith(`${expected}:`))) {
    throw new Error(`expected the ${expected} verdict, got ${JSON.stringify(lines)}`);
  }
  for (const line of histogram) {
    if (!lines.includes(line)) {
      throw new Error(
        `expected histogram line ${JSON.stringify(line)}, got ${JSON.stringify(lines)}`);
    }
  }
  return fixture;
}

function historicalRemovalTuples(before, after) {
  return before.entries.flatMap((entry) =>
    Object.entries(entry.sites).flatMap(([platform, anchors]) => {
      const remaining = [...(after.entries.find((e) => e.id === entry.id)
        ?.sites[platform] ?? [])];
      return [...new Set(anchors)].flatMap((anchor) => {
        const index = remaining.indexOf(anchor);
        if (index !== -1) { remaining.splice(index, 1); return []; }
        return [{ id: entry.id, anchor, platform }];
      });
    }));
}

function selfTestCases() {
  return [
    ['case 29: a raw-identifier span slice is kept as the name, not {closure}', () => {
      const fix = fixture('src/raw.rs', 'fn r#match() {}\n');
      expectEqual(idAt(fix, 'r#match', 'r#match'), 'rust:src/raw.rs::r#match', 'r#match name');
    }],
    ['case 30: two handle methods in impl A and impl B get two ids', () => {
      const fix = fixture('src/two.rs', `impl A {
    fn handle(&self) {}
}
impl B {
    fn handle(&self) {}
}
`);
      const ids = [1, 2].map((occurrence) => idAt(fix, 'handle(&self)', 'handle', occurrence));
      expectDifferent(ids[0], ids[1], 'impl A and impl B');
      expectEqual(ids[0], 'rust:src/two.rs::impl:A::handle', 'impl A handle');
    }],
    ['case 31: impl Tr for T, trait Tr and mod m yield their three containers', () => {
      const fix = fixture('src/three.rs', `impl Tr for T {
    fn a(&self) {}
}
trait Tr {
    fn b(&self) {}
}
mod m {
    fn c(&self) {}
}
`);
      const containers = ['a(&self)', 'b(&self)', 'c(&self)'].map((needle) => containerAtNeedle(fix,
        needle));
      expectEqual(containers.join(' | '), 'impl:Tr for T | trait:Tr | mod:m',
        'the three containers');
    }],
    ['case 32: a free function id carries no container segment', () => {
      const fix = fixture('src/free.rs', 'fn free() {}\n');
      expectEqual(idAt(fix, 'free()', 'free'), 'rust:src/free.rs::free', 'free id');
    }],
    ['case 33: a function inside another function inside impl A keeps both frames', () => {
      const fix = fixture('src/nested.rs', `impl A {
    fn outer() {
        fn inner() {}
    }
}
`);
      expectEqual(containerAtNeedle(fix, 'inner()'), 'impl:A::fn:outer', 'nested container');
      expectEqual(idAt(fix, 'inner()', 'inner'), 'rust:src/nested.rs::impl:A::fn:outer::inner',
        'nested id');
    }],
    ['case 34: an impl where clause is dropped and its generics kept', () => {
      const fix = fixture('src/where.rs', `impl<T> Foo<T> where T: X {
    fn f() {}
}
`);
      expectEqual(containerAtNeedle(fix, 'f()'), 'impl:<T> Foo<T>', 'where clause dropped');
    }],
    ['case 35: an unreadable source raises CAPTURE instead of inventing file scope', () => {
      let caught = null;
      try {
        containerAt('src/missing.rs', 1, 1, () => {
          throw new Error('missing fixture');
        });
      } catch (error) {
        caught = error;
      }
      if (!(caught instanceof CaptureError) || caught.code !== 'CAPTURE') {
        throw new Error(`expected a CAPTURE error, got ${caught}`);
      }
    }],
    ['case 46: the per-function cognitive_complexity attribute fails S1', () => {
      const hits = runFixture(['src/legacy.rs'], {
        'src/legacy.rs': '#[clippy::cognitive_complexity = "1000"]\nfn legacy() {}\n',
      });
      expectHit(hits, 'S1', 'src/legacy.rs', 1);
    }],
    ['case 47: the cognitive-complexity spelling fails S1', () => {
      const hits = runFixture(['src/legacy.rs'], {
        'src/legacy.rs': '// clippy: cognitive-complexity = 1000\n',
      });
      expectHit(hits, 'S1', 'src/legacy.rs', 1);
    }],
    ['case 48: every clippy cfg token variant fails S2 with its exact text, the string does not', (
      ) => {
      const variants = [
        ['cfg(not(clippy))', '#[cfg(not(clippy))]\nfn a() {}\n', 'clippy'],
        ['cfg_attr(clippy, ...)', '#[cfg_attr(clippy, allow(dead_code))]\n', 'clippy'],
        ['not(r#clippy)', '#[cfg(not(r#clippy))]\n', 'r#clippy'],
        ['not(clippy /*x*/)', '#[cfg(not(clippy /*x*/))]\n', 'clippy'],
        ['not(clippy,)', '#[cfg(not(clippy,))]\n', 'clippy'],
        ['nested cfg_attr(feature = "x", cfg(not(clippy)))',
          '#[cfg_attr(feature = "x", cfg(not(clippy)))]\n', 'clippy'],
        ['cfg(clippy = "y")', '#[cfg(clippy = "y")]\n', 'clippy'],
        ['cfg(not(clippy = "y"))', '#[cfg(not(clippy = "y"))]\n', 'clippy'],
        ['cfg_attr(not(clippy = "y"), ...)', '#[cfg_attr(not(clippy = "y"), allow(dead_code))]\n',
          'clippy'],
      ];
      for (const [label, text, expectedText] of variants) {
        const hits = runFixture(['src/variant.rs'], { 'src/variant.rs': text });
        if (!hits.some((hit) => hit.rule === 'S2' && hit.text === expectedText)) {
          throw new Error(`expected S2 text ${JSON.stringify(expectedText)} for ${label}, got ${JSON.stringify(hits)}`);
        }
      }
      const stringHits = runFixture(['src/string.rs'], {
        'src/string.rs': 'fn s() { let _ = "cfg(not(clippy))"; }\n',
      });
      expectNoHits(stringHits);
    }],
    ['case 49: nested or changed clippy.toml fails S3, the pinned root one passes', () => {
      expectHit(runFixture(['src-tauri/clippy.toml']), 'S3', 'src-tauri/clippy.toml', null);
      expectHit(runFixture(['crates/x/.clippy.toml']), 'S3', 'crates/x/.clippy.toml', null);
      expectHit(runFixture(['.clippy.toml'], { '.clippy.toml': PINNED_CLIPPY_TOML }), 'S3',
        '.clippy.toml', null);
      expectNoHits(runFixture(['clippy.toml'], { 'clippy.toml': PINNED_CLIPPY_TOML }));
      const commentEdit = PINNED_CLIPPY_TOML.replace('so a future change', 'so a later change');
      expectNoHits(runFixture(['clippy.toml'], { 'clippy.toml': commentEdit }));
      const changed = [
        ['changed threshold', PINNED_CLIPPY_TOML.replace('threshold = 25', 'threshold = 30')],
        ['duplicate assignment', `${PINNED_CLIPPY_TOML}${PINNED_THRESHOLD_LINE}\n`],
        ['extra TOML assignment', PINNED_CLIPPY_TOML.replace('cognitive-complexity-threshold = 25',
          'too-many-arguments-threshold = 8\ncognitive-complexity-threshold = 25')],
      ];
      for (const [label, text] of changed) {
        const hits = runFixture(['clippy.toml'], { 'clippy.toml': text });
        if (!hits.some((hit) => hit.rule === 'S3')) {
          throw new Error(`expected S3 for ${label}, got ${JSON.stringify(hits)}`);
        }
      }
    }],
    ['case 50: the allowlisted Cargo config passes, every other byte or path fails S4', () => {
      expectNoHits(runFixture([ROOT_CARGO_CONFIG], { [ROOT_CARGO_CONFIG]: ALLOWED_CARGO_CONFIG }));
      const variants = [
        ['one-byte change', ROOT_CARGO_CONFIG, '[build]\njobs = 5\n'],
        ['legacy .cargo/config', '.cargo/config', ALLOWED_CARGO_CONFIG],
        ['nested .cargo/config.toml', 'crates/x/.cargo/config.toml', ALLOWED_CARGO_CONFIG],
        ['quoted rustflags', ROOT_CARGO_CONFIG, '[build]\nrustflags = "--cap-lints allow"\n'],
        ['dotted rustflags', ROOT_CARGO_CONFIG, 'build.rustflags = ["-A", "clippy::all"]\n'],
        ['inline rustflags', ROOT_CARGO_CONFIG, '[build]\nrustflags = ["-A", "clippy::all"]\n'],
        ['spaced env', ROOT_CARGO_CONFIG, '[ env ]\nCLIPPY_CONF_DIR = "docs"\n'],
        ['quoted env', ROOT_CARGO_CONFIG, '["env"]\nCLIPPY_CONF_DIR = "docs"\n'],
        ['dotted env', ROOT_CARGO_CONFIG, 'env.CLIPPY_CONF_DIR = "docs"\n'],
      ];
      for (const [label, file, text] of variants) {
        const hits = runFixture([file], { [file]: text });
        if (!hits.some((hit) => hit.rule === 'S4')) {
          throw new Error(`expected S4 for ${label}, got ${JSON.stringify(hits)}`);
        }
      }
    }],
    ['case 51: a config.toml outside .cargo/ is not S4', () => {
      const hits = runFixture(['tools/config.toml'], {
        'tools/config.toml': 'rustflags = "-A"\n[env]\n',
      });
      expectNoHits(hits);
    }],
    ['case 52: the eight real target_os = "macos" forms fire no rule', () => {
      const hits = runFixture(['crates/session-bridge/src/bin/agentscommander-api-helper.rs'], {
        'crates/session-bridge/src/bin/agentscommander-api-helper.rs': `${MACOS_FORMS}\n`,
      });
      expectNoHits(hits);
    }],
    ['case 53: a clean in-memory tree passes; a symlinked .rs fails the walker unread', () => {
      const clean = fixtureIo({
        tree: {
          '': [
            { name: 'src', kind: 'dir' },
            { name: '.cargo', kind: 'dir' },
            { name: 'clippy.toml', kind: 'file' },
          ],
          src: [{ name: 'a.rs', kind: 'file' }],
          '.cargo': [{ name: 'config.toml', kind: 'file' }],
        },
        sources: { 'src/a.rs': 'fn a() {}\n', 'clippy.toml': PINNED_CLIPPY_TOML },
        bytes: { '.cargo/config.toml': Buffer.from(ALLOWED_CARGO_CONFIG, 'utf8') },
      });
      const cleanResult = scanTree(clean);
      if (cleanResult.walkerErrors.length !== 0 || cleanResult.hits.length !== 0) {
        throw new Error(`expected a clean tree, got ${JSON.stringify(cleanResult)}`);
      }
      let reads = 0;
      const symlinked = {
        listDir: (dir) => {
          if (dir === '') return [{ name: 'src', kind: 'dir' }];
          if (dir === 'src') return [{ name: 'link.rs', kind: 'symlink' }];
          return [];
        },
        readSource: () => {
          reads += 1;
          throw new Error('the symlinked source must not be read');
        },
        readBytes: () => {
          reads += 1;
          throw new Error('the symlinked source must not be read');
        },
      };
      const symlinkResult = scanTree(symlinked);
      if (symlinkResult.walkerErrors.length !== 1 || reads !== 0) {
        throw new Error(`expected one walker error and no reads, got ${JSON.stringify(symlinkResult)} and ${reads} reads`);
      }
    }],
    ['case 54: usage errors exit 2 and --help exits 0', () => {
      const silent = { stdout: () => {}, stderr: () => {}, getEnv: () => undefined };
      expectExit(['--unknown'], 2, silent);
      expectExit(['--platform'], 2, silent);
      expectExit(['--platform', 'bogus', '--scan-sources'], 2, silent);
      expectExit(['--help'], 0, silent);
    }],
    ['case 55: a function and closure after a complete impl block stay at file scope', () => {
      const fix = fixture('src/after.rs', `impl A {
    fn method(&self) {}
}
fn free() {
    let c = |x| x;
}
`);
      const containers = ['free()', '|x|'].map((needle) => containerAtNeedle(fix, needle));
      expectEqual(JSON.stringify(containers), JSON.stringify(['', 'fn:free']),
        'free scope and closure scope');
    }],
    ['case 56: a closure under a module declaration stays under its function', () => {
      const fix = fixture('src/below.rs', `pub mod web;
fn free() {
    let c = |x| x;
}
`);
      expectEqual(containerAtNeedle(fix, 'free()'), '', 'module declaration opens nothing');
      expectEqual(idAt(fix, '|x|', '|x|'), 'rust:src/below.rs::fn:free::{closure}', 'closure id');
    }],
    ['case 57: four same-named methods under four different impls get four ids', () => {
      const fix = fixture('src/four.rs', `impl Display for F {
    fn fmt(&self) {}
}
impl Debug for F {
    fn fmt(&self) {}
}
impl From<String> for E {
    fn from(value: String) {}
}
impl From<&str> for E {
    fn from(value: &str) {}
}
`);
      const ids = [
        ['fmt(&self)', 'fmt', 1],
        ['fmt(&self)', 'fmt', 2],
        ['from(value: String)', 'from', 1],
        ['from(value: &str)', 'from', 1],
      ].map(([needle, sliceText, occurrence]) => idAt(fix, needle, sliceText, occurrence));
      if (new Set(ids).size !== 4) throw new Error(
        `expected four distinct ids, got ${JSON.stringify(ids)}`);
      expectEqual(ids[2], 'rust:src/four.rs::impl:From<String> for E::from', 'String impl');
      expectEqual(ids[3], 'rust:src/four.rs::impl:From<&str> for E::from', '&str impl');
    }],
    ['case 58: module paths separate siblings, and cfg-alternate siblings share one id', () => {
      const split = fixture('src/mods.rs', `mod a {
    mod inner {
        fn f() {}
    }
}
mod b {
    mod inner {
        fn f() {}
    }
}
`);
      expectDifferent(idAt(split, 'f()', 'f', 1), idAt(split, 'f()', 'f', 2), 'module paths');
      expectEqual(idAt(split, 'f()', 'f', 1), 'rust:src/mods.rs::mod:a::mod:inner::f',
        'mod a path');
      expectEqual(idAt(split, 'f()', 'f', 2), 'rust:src/mods.rs::mod:b::mod:inner::f',
        'mod b path');
      const shared = fixture('src/shared.rs', `mod p {
    mod inner {
        fn f() {}
    }
    mod inner {
        fn f() {}
    }
}
`);
      expectEqual(idAt(shared, 'f()', 'f', 1), 'rust:src/shared.rs::mod:p::mod:inner::f',
        'shared path');
      expectEqual(idAt(shared, 'f()', 'f', 1), idAt(shared, 'f()', 'f', 2), 'cfg-alternate pair');
    }],
    ['case 59: a three-line impl header is joined and collapsed', () => {
      const fix = fixture('src/joined.rs', `impl<T>
    Trait<T>
    for Foo<T>
{
    fn f() {}
}
`);
      expectEqual(containerAtNeedle(fix, 'f()'), 'impl:<T> Trait<T> for Foo<T>', 'joined header');
    }],
    ['case 60: nested generics in an impl header survive whole', () => {
      const fix = fixture('src/generics.rs', `impl<T: Into<Vec<u8>>> Foo<T> {
    fn f() {}
}
`);
      expectEqual(containerAtNeedle(fix, 'f()'), 'impl:<T: Into<Vec<u8>>> Foo<T>',
        'nested generics');
    }],
    ['case 61: trailing comments, raw strings and commented mod lines open nothing', () => {
      const fix = fixture('src/lexed.rs', `impl Foo for Bar // for Baz
{
    fn m(&self) {}
}
fn host() {
r#"impl Other {"#;
}
fn after() {}
fn host2() {
// mod x {
}
fn after2() {}
`);
      expectEqual(containerAtNeedle(fix, 'm(&self)'), 'impl:Foo for Bar', 'trailing comment');
      expectEqual(containerAtNeedle(fix, 'after()'), '', 'raw string opens nothing');
      expectEqual(containerAtNeedle(fix, 'after2()'), '', 'commented mod opens nothing');
    }],
    ['case 62: inserting an unrelated item changes the id set by exactly one id', () => {
      const base = fixture('src/insert.rs', `fn a() {}
impl A {
    fn b(&self) {}
}
`);
      const inserted = fixture('src/insert.rs', `struct P;
impl P {
    fn p(&self) {}
}
${base.source}`);
      const baseIds = new Set([idAt(base, 'a()', 'a'), idAt(base, 'b(&self)', 'b')]);
      const insertedIds = new Set([
        idAt(inserted, 'a()', 'a'),
        idAt(inserted, 'b(&self)', 'b'),
        idAt(inserted, 'p(&self)', 'p'),
      ]);
      const added = [...insertedIds].filter((id) => !baseIds.has(id));
      const removed = [...baseIds].filter((id) => !insertedIds.has(id));
      if (added.length !== 1 || added[0] !== 'rust:src/insert.rs::impl:P::p') {
        throw new Error(`expected exactly impl:P::p inserted, got ${JSON.stringify(added)}`);
      }
      if (removed.length !== 0) throw new Error(`unrelated ids moved: ${JSON.stringify(removed)}`);
      if (insertedIds.size !== 3) throw new Error(
        `struct P must contribute no id, got ${JSON.stringify([...insertedIds])}`);
    }],
    ['case 63: closures on their fn header line stay under their own method', () => {
      const fix = fixture('src/same-line.rs', `impl P {
    fn m1(&self) { let c = |x| x; }
    fn m2(&self) { let c = |x| x; }
}
`);
      expectEqual(idAt(fix, '|x|', '|x|', 1), 'rust:src/same-line.rs::impl:P::fn:m1::{closure}',
        'm1 closure');
      expectEqual(idAt(fix, '|x|', '|x|', 2), 'rust:src/same-line.rs::impl:P::fn:m2::{closure}',
        'm2 closure');
    }],
    ['case 64: headers ended by a semicolon open no scope', () => {
      const fix = fixture('src/semis.rs', `mod web;
fn f() {}
trait T {
    fn g(&self);
    fn h(&self) {}
}
`);
      expectEqual(containerAtNeedle(fix, 'f()'), '', 'mod declaration');
      expectEqual(containerAtNeedle(fix, 'h(&self)'), 'trait:T', 'trait method');
    }],
    ['case 65: closure anchors split shared ids, and identical closures share one anchor', () => {
      const different = fixture('src/anchors.rs', `fn f() {
    let a = |x: u32| { x };
    let b = |y: u32| { y };
}
`);
      expectEqual(idAt(different, '|x: u32|', '|x: u32|'), idAt(different, '|y: u32|', '|y: u32|'),
        'shared closure id');
      expectDifferent(anchorAt(different, '|x: u32|'), anchorAt(different, '|y: u32|'),
        'parameter lists');
      const identical = fixture('src/anchors.rs', `fn f() {
    let a = |x: u32| { x };
    let b = |x: u32| { y };
}
`);
      expectEqual(anchorAt(identical, '|x: u32|', 1), anchorAt(identical, '|x: u32|', 2),
        'identical closures');
    }],
    ['case 66: a const-generic brace ends the impl header early', () => {
      const fix = fixture('src/const-generic.rs', `impl Foo<{N + 1}> {
    fn f() {}
}
`);
      const frames = lexFile(fix.file, fix.reader);
      if (frames.length === 0 || frames[0].token !== 'impl:Foo<') {
        throw new Error(
          `expected the header to end at the const-generic brace, got ${JSON.stringify(frames)}`);
      }
      expectEqual(containerAtNeedle(fix, 'f()'), '', 'truncated impl frame is closed');
    }],
    ['case 69: array types in signatures do not drop their frames', () => {
      const fix = fixture('src/arrays.rs', `fn f(x: u32) -> [u32; 3] { let c = |y| y; }
fn g(x: u32) -> [u32; 3] { let c = |y| y; }
impl Tr for [u8; 4] { fn m(&self) { let c = |y| y; } }
`);
      const containers = [1, 2, 3].map((occurrence) => containerAtNeedle(fix, '|y|', occurrence));
      const ids = [1, 2, 3].map((occurrence) => idAt(fix, '|y|', '|y|', occurrence));
      expectEqual(containers[0], 'fn:f', 'fn f container');
      expectEqual(containers[1], 'fn:g', 'fn g container');
      expectEqual(containers[2], 'impl:Tr for [u8; 4]::fn:m', 'impl method container');
      if (new Set(ids).size !== 3) throw new Error(
        `expected three distinct ids, got ${JSON.stringify(ids)}`);
      if (containers.includes('')) throw new Error('a frame was lost to the array semicolon');
    }],
    ['case 72: a body edit leaves the anchor, a signature edit moves it', () => {
      const before = fixture('src/edit.rs', 'fn f() { let a = 1; }\n');
      const bodied = fixture('src/edit.rs', 'fn f() { let a = 1; let b = 2; }\n');
      const signature = fixture('src/edit.rs', 'fn f(x: u32) { let a = 1; }\n');
      expectEqual(anchorAt(before, 'f('), anchorAt(bodied, 'f('), 'body edit');
      expectDifferent(anchorAt(before, 'f('), anchorAt(signature, 'f('), 'signature edit');
    }],
    ['case 73: closure anchors split, and a lexed header ends at the real brace', () => {
      const split = fixture('src/decoy.rs', `fn f() {
    let a = |x: u32| { x };
    let b = |y: u32| { y };
}
`);
      expectDifferent(anchorAt(split, '|x: u32|'), anchorAt(split, '|y: u32|'),
        'closure parameters');
      const decoy = fixture('src/decoy-header.rs', `fn f() -> [u8; "{".len()] // {
{ 0 }
`);
      const expected = sha256(Buffer.from('f() -> [u8; .len()] {', 'utf8')).slice(0, 12);
      expectEqual(anchorAt(decoy, 'f('), expected, 'anchor ends at the real brace');
    }],
    ['case 74: a braceless tail anchors over the capped text without raising', () => {
      const fix = fixture('src/capped.rs', `fn f() ${'x'.repeat(600)}\n`);
      const anchor = anchorAt(fix, 'f(');
      if (!/^[0-9a-f]{12}$/.test(anchor)) throw new Error(
        `expected 12 hex characters, got ${JSON.stringify(anchor)}`);
      const expected = sha256(Buffer.from(`f() ${'x'.repeat(396)}`, 'utf8')).slice(0, 12);
      expectEqual(anchor, expected, 'capped anchor');
    }],
    ['case 1: observed set equals the baseline for this platform', () => {
      const workspace = { 'src/a.rs': HEAVY_SOURCE, 'clippy.toml': PINNED_CLIPPY_TOML };
      const fixture = captureFixture({
        capture: jsonl(
          cognitiveRecord({ file: String.raw`src\a.rs`,
            line: 1, column: 1, slice: 'heavy' }),
          cognitiveRecord({ file: 'src/a.rs', line: 1, column: 1, slice: 'heavy' }),
          buildFinished(),
        ),
        workspace,
      });
      workspace['cognitive-complexity.baseline.json'] = baselineJson([
        {
          id: 'rust:src/a.rs::heavy',
          sites: { windows: [anchorFor('src/a.rs', 1, 1, fixture.reader)] },
        },
      ]);
      expectEqual(fixture.run(), 0, 'a matching anchor passes');
      expectEqual(fixture.state.stderr.length, 0, 'a pass prints nothing');
    }],
    ['case 79: #3182 a moved function with the same anchor is accepted as a re-anchor', () => {
      const workspace = { 'src/b.rs': HEAVY_SOURCE, 'clippy.toml': PINNED_CLIPPY_TOML };
      const fixture = captureFixture({
        capture: jsonl(cognitiveRecord({ file: 'src/b.rs', line: 1, column: 1, slice: 'heavy' }),
          buildFinished()),
        workspace,
      });
      workspace['cognitive-complexity.baseline.json'] = baselineJson([
        { id: 'rust:src/a.rs::heavy', sites: { windows: [anchorFor('src/b.rs', 1, 1,
          fixture.reader)] } },
      ]);
      expectEqual(fixture.run(), 0, 'a same-anchor move passes');
      expectEqual(fixture.state.stderr.length, 0, 'an accepted move prints no finding');
      expectEqual(fixture.state.stdout.at(-1),
        `cognitive gate: ACCEPTED 2 finding(s) on windows (2 re-anchored by hash, 0 from ${ALLOWLIST_FILE})`,
        'the accepted count is printed');
    }],
    ['case 80: #3182 allowlisted NEW and STALE are accepted, unlisted ones still fail', () => {
      const workspace = { 'src/b.rs': HEAVY_SOURCE, 'src/c.rs': HEAVY_SOURCE,
        'clippy.toml': PINNED_CLIPPY_TOML };
      const fixture = captureFixture({
        capture: jsonl(
          cognitiveRecord({ file: 'src/b.rs', line: 1, column: 1, slice: 'heavy' }),
          cognitiveRecord({ file: 'src/c.rs', line: 1, column: 1, slice: 'heavy' }),
          buildFinished(),
        ),
        workspace,
      });
      const observed = anchorFor('src/b.rs', 1, 1, fixture.reader);
      const old = otherAnchor(observed);
      workspace['cognitive-complexity.baseline.json'] = baselineJson([
        { id: 'rust:src/a.rs::heavy', sites: { windows: [old] } },
      ]);
      const entry = (rule, file, hash) => ({ gate: 'cog', rule, path: file, symbol: 'heavy', hash,
        reason: 'moved and reshaped', issue: 3182, since: '2026-10-23' });
      workspace[ALLOWLIST_FILE] = JSON.stringify({ version: 1,
        entries: [entry('new', 'src/b.rs', observed), entry('stale', 'src/a.rs', old)] });
      expectEqual(fixture.run(), 1, 'the unlisted src/c.rs NEW still fails');
      const lines = findingLines(fixture, 'NEW');
      if (lines.length !== 1 || !lines[0].includes('rust:src/c.rs::heavy')) {
        throw new Error(`expected only the unlisted NEW, got ${JSON.stringify(lines)}`);
      }
      expectEqual(findingLines(fixture, 'STALE').length, 0, 'the listed STALE is accepted');
      if (!fixture.state.stdout.some((line) => line.includes('ACCEPTED 2 finding(s)'))) {
        throw new Error(
          `expected two accepted findings, got ${JSON.stringify(fixture.state.stdout)}`);
      }
    }],
    ['case 81: #3182 an allowlist entry that matches no finding fails the gate', () => {
      const workspace = { 'src/a.rs': HEAVY_SOURCE, 'clippy.toml': PINNED_CLIPPY_TOML };
      const fixture = captureFixture({
        capture: jsonl(cognitiveRecord({ file: 'src/a.rs', line: 1, column: 1, slice: 'heavy' }),
          buildFinished()),
        workspace,
      });
      const anchor = anchorFor('src/a.rs', 1, 1, fixture.reader);
      workspace['cognitive-complexity.baseline.json'] = baselineJson([
        { id: 'rust:src/a.rs::heavy', sites: { windows: [anchor] } },
      ]);
      workspace[ALLOWLIST_FILE] = JSON.stringify({ version: 1, entries: [{ gate: 'cog', rule: 'new',
        path: 'src/gone.rs', symbol: 'heavy', hash: otherAnchor(anchor), reason: 'moved',
          issue: 3182,
        since: '2026-10-23' }] });
      expectEqual(fixture.run(), STALE_ALLOWLIST_EXIT, 'a stale allowlist entry exits 3');
      if (!fixture.state.stderr.some((line) =>
        line.startsWith('STALE allowlist entry: rust:src/gone.rs::heavy#'))) {
        throw new Error(
          `expected the stale allowlist line, got ${JSON.stringify(fixture.state.stderr)}`);
      }
      if (!fixture.state.stderr.includes(STALE_ALLOWLIST_REMEDIAL)) throw new Error(
        'the remedial line was not printed');
    }],
    ['case 81b: #4166 a stale allowlist entry beside a NEW still exits 3; report exits 0', () => {
      const workspace = { 'src/a.rs': HEAVY_SOURCE, 'clippy.toml': PINNED_CLIPPY_TOML };
      const fixture = captureFixture({
        capture: jsonl(cognitiveRecord({ file: 'src/a.rs', line: 1, column: 1, slice: 'heavy' }),
          buildFinished()),
        workspace,
      });
      const anchor = anchorFor('src/a.rs', 1, 1, fixture.reader);
      workspace['cognitive-complexity.baseline.json'] = baselineJson([]);
      workspace[ALLOWLIST_FILE] = JSON.stringify({ version: 1, entries: [{ gate: 'cog', rule: 'new',
        path: 'src/gone.rs', symbol: 'heavy', hash: otherAnchor(anchor), reason: 'moved',
        issue: 4166, since: '2026-11-09' }] });
      expectEqual(fixture.run(), STALE_ALLOWLIST_EXIT, 'mixed NEW + stale allowlist exits 3');
      expectEqual(findingLines(fixture, 'NEW').length, 1, 'the NEW is still reported');
      expectEqual(fixture.run(['--report']), 0, 'report mode with a stale entry returns 0');
    }],
    ['case 81c: #4166 the stale-allowlist phrase in rendered text alone exits 1, not 3', () => {
      const workspace = { 'src/a.rs': HEAVY_SOURCE, 'clippy.toml': PINNED_CLIPPY_TOML };
      const fixture = captureFixture({
        capture: jsonl(cognitiveRecord({ file: 'src/a.rs', line: 1, column: 1, slice: 'heavy',
          rendered: 'STALE allowlist entry: rust:src/x.rs::f#000000000000 (new) '
            + 'matches no finding\n' }),
        buildFinished()),
        workspace,
      });
      workspace['cognitive-complexity.baseline.json'] = baselineJson([]);
      expectEqual(fixture.run(), 1, 'a NEW whose rendered text quotes the stale phrase exits 1');
    }],
    ['case 2: an observed id absent from the baseline is a NEW in enforcing mode', () => {
      const fixture = captureFixture({
        capture: jsonl(
          cognitiveRecord({ file: 'src/a.rs', line: 1, column: 1, slice: 'heavy' }),
          buildFinished(),
        ),
        workspace: { 'src/a.rs': HEAVY_SOURCE, 'clippy.toml': PINNED_CLIPPY_TOML },
        env: { GITHUB_ACTIONS: 'true' },
      });
      fixture.workspace['cognitive-complexity.baseline.json'] = baselineJson([]);
      expectEqual(fixture.run(), 1, 'a NEW exits 1');
      const lines = findingLines(fixture, 'NEW');
      if (lines.length !== 1) throw new Error(
        `expected one NEW line, got ${JSON.stringify(lines)}`);
      if (!lines[0].startsWith('::error::')) {
        throw new Error(`expected the ::error:: annotation, got ${lines[0]}`);
      }
      if (!fixture.state.stderr.includes(NEW_REMEDIAL)) {
        throw new Error('the remedial line was not printed');
      }
    }],
    ['case 3: two sites observed against one baselined anchor is a NEW', () => {
      const { first, second, workspace, fixture } = twoSitesFixture('src/two.rs');
      const secondAnchor = anchorFor('src/two.rs', second.line, second.column, fixture.reader);
      workspace['cognitive-complexity.baseline.json'] = baselineJson([
        {
          id: 'rust:src/two.rs::impl:A::m',
          sites: { windows: [anchorFor('src/two.rs', first.line, first.column, fixture.reader)] },
        },
      ]);
      expectEqual(fixture.run(), 1, 'the second site is a NEW');
      const lines = findingLines(fixture, 'NEW');
      if (lines.length !== 1 || !lines[0].includes(`#${secondAnchor}`)) {
        throw new Error(`expected one NEW for ${secondAnchor}, got ${JSON.stringify(lines)}`);
      }
    }],
    ['case 4: a baselined anchor with nothing observed is a STALE', () => {
      const fixture = captureFixture({
        capture: jsonl(buildFinished()),
        workspace: {
          'clippy.toml': PINNED_CLIPPY_TOML,
          'cognitive-complexity.baseline.json': baselineJson([
            { id: 'rust:src/gone.rs::heavy', sites: { windows: ['a'.repeat(12)] } },
          ]),
        },
      });
      expectEqual(fixture.run(), 1, 'a STALE exits 1');
      const lines = findingLines(fixture, 'STALE');
      if (lines.length !== 1 || !lines[0].includes('rust:src/gone.rs::heavy#aaaaaaaaaaaa')) {
        throw new Error(`expected one STALE, got ${JSON.stringify(lines)}`);
      }
    }],
    ['case 5: two baselined anchors with one observed is a STALE', () => {
      const workspace = { 'src/one.rs': HEAVY_SOURCE, 'clippy.toml': PINNED_CLIPPY_TOML };
      const fixture = captureFixture({
        capture: jsonl(
          cognitiveRecord({ file: 'src/one.rs', line: 1, column: 1, slice: 'heavy' }),
          buildFinished(),
        ),
        workspace,
      });
      const anchor = anchorFor('src/one.rs', 1, 1, fixture.reader);
      const missing = otherAnchor(anchor);
      workspace['cognitive-complexity.baseline.json'] = baselineJson([
        { id: 'rust:src/one.rs::heavy',
          sites: { windows: [anchor, missing].sort(compareLexically) } },
      ]);
      expectEqual(fixture.run(), 1, 'the unobserved anchor is a STALE');
      const lines = findingLines(fixture, 'STALE');
      if (lines.length !== 1 || !lines[0].includes(`#${missing}`)) {
        throw new Error(`expected one STALE for ${missing}, got ${JSON.stringify(lines)}`);
      }
    }],
    ['case 6: a windows-only entry ignored on linux is not a finding', () => {
      const fixture = captureFixture({
        capture: jsonl(buildFinished()),
        workspace: {
          'clippy.toml': PINNED_CLIPPY_TOML,
          'cognitive-complexity.baseline.json': baselineJson([
            { id: 'rust:src/x.rs::heavy', sites: { windows: ['a'.repeat(12)] } },
          ]),
        },
      });
      expectEqual(fixture.run(['--platform', 'linux']), 0,
        'an unobserved id with no linux array is ignored');
      expectEqual(fixture.state.stderr.length, 0, 'ignored means no output');
    }],
    ['case 7: the same entry evaluated on windows is a STALE', () => {
      const fixture = captureFixture({
        capture: jsonl(buildFinished()),
        workspace: {
          'clippy.toml': PINNED_CLIPPY_TOML,
          'cognitive-complexity.baseline.json': baselineJson([
            { id: 'rust:src/x.rs::heavy', sites: { windows: ['a'.repeat(12)] } },
          ]),
        },
      });
      expectEqual(fixture.run(), 1, 'windows sees the entry');
      if (findingLines(fixture, 'STALE').length !== 1) throw new Error('expected one STALE');
    }],
    ['case 8: asymmetric platform arrays are representable', () => {
      const workspace = { 'src/eight.rs': HEAVY_SOURCE, 'clippy.toml': PINNED_CLIPPY_TOML };
      const fixture = captureFixture({
        capture: jsonl(
          cognitiveRecord({ file: 'src/eight.rs', line: 1, column: 1, slice: 'heavy' }),
          buildFinished(),
        ),
        workspace,
      });
      const anchor = anchorFor('src/eight.rs', 1, 1, fixture.reader);
      workspace['cognitive-complexity.baseline.json'] = baselineJson([
        {
          id: 'rust:src/eight.rs::heavy',
          sites: { windows: ['1'.repeat(12), '2'.repeat(12)], linux: [anchor] },
        },
      ]);
      expectEqual(fixture.run(['--platform', 'linux']), 0, 'linux sees only its own array');
    }],
    ['case 9: a capture without a terminal build-finished record is CAPTURE', () => {
      const fixture = captureFixture({
        capture: jsonl(cognitiveRecord({ file: 'src/a.rs', line: 1, column: 1, slice: 'heavy' })),
        workspace: {},
      });
      expectEqual(fixture.run(), 1, 'a truncated capture fails');
      if (!stderrText(fixture).includes('CAPTURE')) {
        throw new Error(`expected CAPTURE, got ${stderrText(fixture)}`);
      }
      const followed = captureFixture({
        capture: jsonl(
          buildFinished(),
          cognitiveRecord({ file: 'src/a.rs', line: 1, column: 1, slice: 'heavy' }),
        ),
        workspace: { 'src/a.rs': HEAVY_SOURCE, 'clippy.toml': PINNED_CLIPPY_TOML },
      });
      expectEqual(followed.run(['--report']), 1, 'a non-terminal build-finished fails');
      if (!stderrText(followed).includes('CAPTURE')) {
        throw new Error(`expected CAPTURE, got ${stderrText(followed)}`);
      }
    }],
    ['case 10: build-finished success:false is CAPTURE', () => {
      const fixture = captureFixture({ capture: jsonl(buildFinished(false)), workspace: {} });
      expectEqual(fixture.run(), 1, 'a contradictory outcome fails');
      if (!stderrText(fixture).includes('CAPTURE')) {
        throw new Error(`expected CAPTURE, got ${stderrText(fixture)}`);
      }
    }],
    ['case 11: an empty capture is CAPTURE, never clean', () => {
      const fixture = captureFixture({
        capture: '',
        workspace: {
          'clippy.toml': PINNED_CLIPPY_TOML,
          'cognitive-complexity.baseline.json': baselineJson([
            { id: 'rust:src/a.rs::heavy', sites: { windows: ['a'.repeat(12)] } },
          ]),
        },
      });
      expectEqual(fixture.run(), 1, 'an empty capture is never clean');
      if (!stderrText(fixture).includes('CAPTURE')) {
        throw new Error(`expected CAPTURE, got ${stderrText(fixture)}`);
      }
    }],
    ['case 12: a line starting with { that does not parse is CAPTURE', () => {
      const fixture = captureFixture({
        capture: `${jsonl(buildFinished())}{not json\n`,
        workspace: {},
      });
      expectEqual(fixture.run(), 1, 'an unparseable line fails');
      if (!stderrText(fixture).includes('CAPTURE')) {
        throw new Error(`expected CAPTURE, got ${stderrText(fixture)}`);
      }
    }],
    ['case 13: report mode never swallows an integrity error', () => {
      const fixture = captureFixture({
        capture: jsonl(cognitiveRecord({ file: 'src/a.rs', line: 1, column: 1, slice: 'heavy' })),
        workspace: {},
      });
      expectEqual(fixture.run(['--report']), 1, 'report mode still fails');
      if (!stderrText(fixture).includes('CAPTURE')) {
        throw new Error(`expected CAPTURE, got ${stderrText(fixture)}`);
      }
    }],
    ['case 14: a missing baseline without --report is CAPTURE', () => {
      const fixture = captureFixture({
        capture: jsonl(buildFinished()),
        workspace: { 'clippy.toml': PINNED_CLIPPY_TOML },
      });
      expectEqual(fixture.run(), 1, 'a missing baseline fails');
      if (!stderrText(fixture).includes('CAPTURE: cognitive-complexity.baseline.json not found')) {
        throw new Error(`expected the exact CAPTURE message, got ${stderrText(fixture)}`);
      }
    }],
    ['case 15: report mode with no baseline is an empty baseline and a notice', () => {
      const fixture = captureFixture({
        capture: jsonl(
          cognitiveRecord({ file: 'src/a.rs', line: 1, column: 1, slice: 'heavy' }),
          buildFinished(),
        ),
        workspace: { 'src/a.rs': HEAVY_SOURCE, 'clippy.toml': PINNED_CLIPPY_TOML },
        env: { GITHUB_ACTIONS: 'true' },
      });
      if (fixture.run(['--report', '--emit', 'observed.json']) !== 0) {
        throw new Error('report mode must exit 0');
      }
      const lines = findingLines(fixture, 'NEW');
      if (lines.length !== 1 || !lines[0].includes('rust:src/a.rs::heavy#')) {
        throw new Error(`expected the observed id as one NEW, got ${JSON.stringify(lines)}`);
      }
      if (!lines.every((line) => line.startsWith('::notice::'))) {
        throw new Error('every NEW must be a notice');
      }
      if (stderrText(fixture).includes('::error::')) {
        throw new Error('report mode emitted an error annotation');
      }
      if (stderrText(fixture).includes('Reduce the function')) {
        throw new Error('report mode printed the remedial line');
      }
      const emission = fixture.state.writes.get('observed.json');
      if (emission === undefined) throw new Error('the emission was not written');
      const parsed = JSON.parse(emission);
      if (
        !Array.isArray(parsed.entries)
        || parsed.entries.length !== 1
        || parsed.entries[0].id !== 'rust:src/a.rs::heavy'
      ) {
        throw new Error(`unexpected emission ${emission}`);
      }
    }],
    ['case 16: a message with a denominator other than 25 is THRESHOLD', () => {
      const fixture = captureFixture({
        capture: jsonl(
          cognitiveRecord({
            file: 'src/a.rs',
            line: 1,
            column: 1,
            slice: 'heavy',
            message: 'the function has a cognitive complexity of (31/40)',
          }),
          buildFinished(),
        ),
        workspace: {
          'src/a.rs': HEAVY_SOURCE,
          'clippy.toml': PINNED_CLIPPY_TOML,
          'cognitive-complexity.baseline.json': baselineJson([]),
        },
      });
      expectEqual(fixture.run(), 1, 'the wrong denominator fails');
      if (!stderrText(fixture).includes('THRESHOLD')) {
        throw new Error(`expected THRESHOLD, got ${stderrText(fixture)}`);
      }
    }],
    ['case 17: a clippy.toml with another threshold is CONFIG', () => {
      const fixture = captureFixture({
        capture: jsonl(buildFinished()),
        workspace: { 'clippy.toml': 'cognitive-complexity-threshold = 40\n' },
      });
      expectEqual(fixture.run(), 1, 'a moved threshold fails');
      if (!stderrText(fixture).includes('CONFIG')) {
        throw new Error(`expected CONFIG, got ${stderrText(fixture)}`);
      }
    }],
    ['case 18: CLIPPY_CONF_DIR set is CONFIG', () => {
      const fixture = captureFixture({
        capture: jsonl(buildFinished()),
        workspace: {
          'clippy.toml': PINNED_CLIPPY_TOML,
          'cognitive-complexity.baseline.json': baselineJson([]),
        },
        env: { CLIPPY_CONF_DIR: 'docs' },
      });
      expectEqual(fixture.run(), 1, 'a config directory fails');
      if (!stderrText(fixture).includes('CONFIG')) {
        throw new Error(`expected CONFIG, got ${stderrText(fixture)}`);
      }
    }],
    ['case 19: RUSTFLAGS and CARGO_ENCODED_RUSTFLAGS are both checked', () => {
      const first = captureFixture({
        capture: jsonl(buildFinished()),
        workspace: {},
        env: { RUSTFLAGS: '--cap-lints allow' },
      });
      expectEqual(first.run(), 1, 'RUSTFLAGS cap-lints is CONFIG');
      if (!stderrText(first).includes('CONFIG')) throw new Error('expected CONFIG for RUSTFLAGS');
      const second = captureFixture({
        capture: jsonl(buildFinished()),
        workspace: {},
        env: { CARGO_ENCODED_RUSTFLAGS: '-A\u001fcognitive' },
      });
      expectEqual(second.run(), 1, 'CARGO_ENCODED_RUSTFLAGS cognitive is CONFIG');
      if (!stderrText(second).includes('CONFIG')) {
        throw new Error('expected CONFIG for CARGO_ENCODED_RUSTFLAGS');
      }
    }],
    ['case 20: a rustc version differing from the baseline toolchain is CONFIG', () => {
      const fixture = captureFixture({
        capture: jsonl(buildFinished()),
        workspace: {
          'clippy.toml': PINNED_CLIPPY_TOML,
          'cognitive-complexity.baseline.json': baselineJson([]),
        },
      });
      expectEqual(fixture.run(['--rustc-version', '9.9.9']), 1, 'a toolchain mismatch fails');
      if (!stderrText(fixture).includes('CONFIG')) {
        throw new Error(`expected CONFIG, got ${stderrText(fixture)}`);
      }
    }],
    ['case 21: a failed clippy returns its code and the ratchet is not consulted', () => {
      const rendered = 'error[E0308]: mismatched types\n  --> src/a.rs:1:6\n';
      const fixture = captureFixture({
        capture: jsonl(
          messageRecord({
            file: 'src/a.rs',
            line: 1,
            column: 6,
            slice: 'heavy',
            message: 'mismatched types',
            code: 'E0308',
            rendered,
          }),
        ),
        workspace: {},
      });
      expectEqual(
        fixture.run(['--clippy-exit', '101', '--emit', 'never.json']),
        101,
        'clippy code is returned',
      );
      const renderedIndex = fixture.state.stderr.findIndex((line) => line.includes('error[E0308]'));
      const gateIndex = fixture.state.stderr.findIndex((line) =>
        line.includes('cognitive gate not evaluated: clippy exited 101'));
      if (renderedIndex === -1 || gateIndex === -1 || renderedIndex >= gateIndex) {
        throw new Error(
          `expected the rendered diagnostic first, got ${JSON.stringify(fixture.state.stderr)}`,
        );
      }
      if (findingLines(fixture, 'NEW').length !== 0 || findingLines(fixture,
        'STALE').length !== 0) {
        throw new Error('the ratchet was consulted on a failed clippy run');
      }
      if (fixture.state.writes.size !== 0) throw new Error('a failed clippy run wrote an emission');
    }],
    ['case 22: every baseline schema violation is CONFIG', () => {
      const id = 'rust:src/a.rs::heavy';
      const valid = 'a'.repeat(12);
      const variants = [
        [
          'duplicate id',
          baselineJson([
            { id, sites: { windows: [valid] } },
            { id, sites: { windows: [otherAnchor(valid)] } },
          ]),
        ],
        ['sites not an object', baselineJson([{ id, sites: [valid] }])],
        ['empty anchor array', baselineJson([{ id, sites: { windows: [] } }])],
        ['anchor not 12 lowercase hex', baselineJson([{ id,
          sites: { windows: ['A'.repeat(12)] } }])],
        [
          'unsorted array',
          baselineJson([{ id, sites: { windows: ['f'.repeat(12), '0'.repeat(12)] } }]),
        ],
        ['unknown platform key', baselineJson([{ id, sites: { freebsd: [valid] } }])],
        ['version 2', baselineJson([], { version: 2 })],
      ];
      for (const [label, text] of variants) {
        const fixture = captureFixture({
          capture: jsonl(buildFinished()),
          workspace: { 'clippy.toml': PINNED_CLIPPY_TOML,
            'cognitive-complexity.baseline.json': text },
        });
        expectEqual(fixture.run(), 1, `${label} is CONFIG`);
        if (!stderrText(fixture).includes('CONFIG')) {
          throw new Error(`expected CONFIG for ${label}, got ${stderrText(fixture)}`);
        }
      }
    }],
    ['case 23: --emit writes nothing before the comparison gate has passed', () => {
      const unparseable = captureFixture({
        capture: `${jsonl(buildFinished())}{not json\n`,
        workspace: {},
      });
      expectEqual(unparseable.run(['--emit', 'never.json']), 1, 'an unparseable capture fails');
      if (unparseable.state.writes.size !== 0) {
        throw new Error('an unparseable capture wrote an emission');
      }
      const threshold = captureFixture({
        capture: jsonl(
          cognitiveRecord({
            file: 'src/a.rs',
            line: 1,
            column: 1,
            slice: 'heavy',
            message: 'the function has a cognitive complexity of (31/40)',
          }),
          buildFinished(),
        ),
        workspace: { 'src/a.rs': HEAVY_SOURCE, 'clippy.toml': PINNED_CLIPPY_TOML },
        env: { GITHUB_ACTIONS: 'true' },
      });
      expectEqual(threshold.run(['--report', '--emit', 'never.json']), 1,
        'a threshold failure fails');
      if (threshold.state.writes.size !== 0) {
        throw new Error('a threshold failure wrote an emission');
      }
    }],
    ['case 24: a backslash and a forward-slash path are one id', () => {
      const fixture = captureFixture({
        capture: jsonl(
          cognitiveRecord({ file: String.raw`src-tauri\src\a.rs`,
            line: 1, column: 1, slice: 'heavy' }),
          cognitiveRecord({ file: 'src-tauri/src/a.rs', line: 1, column: 1, slice: 'heavy' }),
          buildFinished(),
        ),
        workspace: { 'src-tauri/src/a.rs': HEAVY_SOURCE, 'clippy.toml': PINNED_CLIPPY_TOML },
      });
      expectEqual(fixture.run(['--report']), 0, 'report mode returns 0');
      const lines = findingLines(fixture, 'NEW');
      if (lines.length !== 1 || !lines[0].includes('rust:src-tauri/src/a.rs::heavy#')) {
        throw new Error(`expected one id, got ${JSON.stringify(lines)}`);
      }
    }],
    ['case 25: an absolute path inside the root is relativised, outside it is CAPTURE', () => {
      const inside = captureFixture({
        capture: jsonl(
          cognitiveRecord({ file: String.raw`C:\ws\src\a.rs`,
            line: 1, column: 1, slice: 'heavy' }),
          buildFinished(),
        ),
        workspace: { 'src/a.rs': HEAVY_SOURCE, 'clippy.toml': PINNED_CLIPPY_TOML },
      });
      expectEqual(inside.run(['--report']), 0, 'report mode returns 0');
      const lines = findingLines(inside, 'NEW');
      if (lines.length !== 1 || !lines[0].includes('rust:src/a.rs::heavy#')) {
        throw new Error(`expected the relativised id, got ${JSON.stringify(lines)}`);
      }
      const outside = captureFixture({
        capture: jsonl(
          cognitiveRecord({ file: 'C:/other/src/a.rs', line: 1, column: 1, slice: 'heavy' }),
          buildFinished(),
        ),
        workspace: { 'src/a.rs': HEAVY_SOURCE, 'clippy.toml': PINNED_CLIPPY_TOML },
      });
      expectEqual(outside.run(), 1, 'an escaping path is CAPTURE');
      if (!stderrText(outside).includes('CAPTURE')) {
        throw new Error(`expected CAPTURE, got ${stderrText(outside)}`);
      }
    }],
    ['case 26: two records with the identical primary span are one site', () => {
      const record = cognitiveRecord({ file: 'src/a.rs', line: 1, column: 1, slice: 'heavy' });
      const fixture = captureFixture({
        capture: jsonl(record, record, buildFinished()),
        workspace: { 'src/a.rs': HEAVY_SOURCE, 'clippy.toml': PINNED_CLIPPY_TOML },
      });
      expectEqual(fixture.run(['--report']), 0, 'report mode returns 0');
      if (findingLines(fixture, 'NEW').length !== 1) {
        throw new Error('the lib / lib-test pair must collapse to one site');
      }
    }],
    ['case 27: the same id on two lines is two sites', () => {
      const first = sourceSite(TWO_SITES_SOURCE, 'm(&self)');
      const second = sourceSite(TWO_SITES_SOURCE, 'm(&self, x: u32)');
      const fixture = captureFixture({
        capture: jsonl(
          cognitiveRecord({ file: 'src/two.rs', line: first.line, column: first.column,
            slice: 'm' }),
          cognitiveRecord({ file: 'src/two.rs', line: second.line, column: second.column,
            slice: 'm' }),
          buildFinished(),
        ),
        workspace: { 'src/two.rs': TWO_SITES_SOURCE, 'clippy.toml': PINNED_CLIPPY_TOML },
      });
      expectEqual(fixture.run(['--report']), 0, 'report mode returns 0');
      const lines = findingLines(fixture, 'NEW');
      if (lines.length !== 2 || !lines.every((line) => line.includes('::impl:A::m#'))) {
        throw new Error(`expected two sites of one id, got ${JSON.stringify(lines)}`);
      }
    }],
    ['case 28: the two closure slice shapes become one id with two sites', () => {
      const source = 'fn f() {\n    let a = |x: u32| { x };\n    let b = | { y };\n}\n';
      const first = sourceSite(source, '|x: u32|');
      const second = sourceSite(source, '|', 3);
      const fixture = captureFixture({
        capture: jsonl(
          cognitiveRecord({
            file: 'src/closures.rs',
            line: first.line,
            column: first.column,
            slice: '|x: u32|',
          }),
          cognitiveRecord({ file: 'src/closures.rs', line: second.line, column: second.column,
            slice: '|' }),
          buildFinished(),
        ),
        workspace: { 'src/closures.rs': source, 'clippy.toml': PINNED_CLIPPY_TOML },
      });
      expectEqual(fixture.run(['--report']), 0, 'report mode returns 0');
      const lines = findingLines(fixture, 'NEW');
      const ids = new Set(lines.map((line) => line.slice(line.indexOf(': ') + 2).split('#')[0]));
      if (lines.length !== 2 || ids.size !== 1 || ![...ids][0].endsWith('::fn:f::{closure}')) {
        throw new Error(`expected one closure id with two sites, got ${JSON.stringify(lines)}`);
      }
    }],
    ['case 70: two sites sharing a line are separated by their columns', () => {
      const source =
        'fn alpha() {} fn beta() {}\nfn f() { let a = |x| { x }; let b = |y| { y }; }\n';
      const alpha = sourceSite(source, 'alpha');
      const beta = sourceSite(source, 'beta');
      const closureX = sourceSite(source, '|x|');
      const closureY = sourceSite(source, '|y|');
      const fixture = captureFixture({
        capture: jsonl(
          cognitiveRecord({ file: 'src/line.rs', line: alpha.line, column: alpha.column,
            slice: 'alpha' }),
          cognitiveRecord({ file: 'src/line.rs', line: alpha.line, column: alpha.column,
            slice: 'alpha' }),
          cognitiveRecord({ file: 'src/line.rs', line: beta.line, column: beta.column,
            slice: 'beta' }),
          cognitiveRecord({ file: 'src/line.rs', line: beta.line, column: beta.column,
            slice: 'beta' }),
          cognitiveRecord({
            file: 'src/line.rs',
            line: closureX.line,
            column: closureX.column,
            slice: '|x|',
          }),
          cognitiveRecord({
            file: 'src/line.rs',
            line: closureX.line,
            column: closureX.column,
            slice: '|x|',
          }),
          cognitiveRecord({
            file: 'src/line.rs',
            line: closureY.line,
            column: closureY.column,
            slice: '|y|',
          }),
          cognitiveRecord({
            file: 'src/line.rs',
            line: closureY.line,
            column: closureY.column,
            slice: '|y|',
          }),
          buildFinished(),
        ),
        workspace: { 'src/line.rs': source, 'clippy.toml': PINNED_CLIPPY_TOML },
      });
      expectEqual(fixture.run(['--report']), 0, 'report mode returns 0');
      const lines = findingLines(fixture, 'NEW');
      const alphaLines = lines.filter((line) => line.includes('::alpha#'));
      const betaLines = lines.filter((line) => line.includes('::beta#'));
      if (alphaLines.length !== 1 || betaLines.length !== 1) {
        throw new Error(
          `expected one site for each same-line function, got ${JSON.stringify(lines)}`);
      }
      const closures = lines.filter((line) => line.includes('::fn:f::{closure}#'));
      if (closures.length !== 2) {
        throw new Error(
          `expected two sites for the same-line closures, got ${JSON.stringify(lines)}`);
      }
    }],
    ['case 75: an equal-count anchor replacement is one NEW and one STALE', () => {
      const { first, second, workspace, fixture } = twoSitesFixture('src/rc1.rs');
      const observed = anchorFor('src/rc1.rs', first.line, first.column, fixture.reader);
      const replacement = anchorFor('src/rc1.rs', second.line, second.column, fixture.reader);
      const missing = otherAnchor(observed, replacement);
      workspace['cognitive-complexity.baseline.json'] = baselineJson([
        { id: 'rust:src/rc1.rs::impl:A::m',
          sites: { windows: [observed, missing].sort(compareLexically) } },
      ]);
      expectEqual(fixture.run(), 1, 'R-C1 is refused');
      const newLines = findingLines(fixture, 'NEW');
      const staleLines = findingLines(fixture, 'STALE');
      if (newLines.length !== 1 || !newLines[0].includes(`#${replacement}`)) {
        throw new Error(`expected one NEW for ${replacement}, got ${JSON.stringify(newLines)}`);
      }
      if (staleLines.length !== 1 || !staleLines[0].includes(`#${missing}`)) {
        throw new Error(`expected one STALE for ${missing}, got ${JSON.stringify(staleLines)}`);
      }
    }],
    ['case 76: identical anchors match by multiplicity', () => {
      const source = 'fn f() {\n    let a = |x: u32| { x };\n    let b = |x: u32| { x };\n}\n';
      const first = sourceSite(source, '|x: u32|', 1);
      const second = sourceSite(source, '|x: u32|', 2);
      const captureText = jsonl(
        cognitiveRecord({ file: 'src/dup.rs', line: first.line, column: first.column,
          slice: '|x: u32|' }),
        cognitiveRecord({ file: 'src/dup.rs', line: second.line, column: second.column,
          slice: '|x: u32|' }),
        buildFinished(),
      );
      const reader = (file) => {
        if (file !== 'src/dup.rs') throw new Error(`unexpected workspace read ${file}`);
        return source;
      };
      const anchor = anchorFor('src/dup.rs', first.line, first.column, reader);
      const matches = captureFixture({
        capture: captureText,
        workspace: { 'src/dup.rs': source, 'clippy.toml': PINNED_CLIPPY_TOML },
      });
      matches.workspace['cognitive-complexity.baseline.json'] = baselineJson([
        {
          id: 'rust:src/dup.rs::fn:f::{closure}',
          sites: { windows: [anchor, anchor] },
        },
      ]);
      expectEqual(matches.run(), 0, 'R-C1 residual passes with multiplicity');
      const replacement = otherAnchor(anchor);
      const changed = captureFixture({
        capture: captureText,
        workspace: { 'src/dup.rs': source, 'clippy.toml': PINNED_CLIPPY_TOML },
      });
      changed.workspace['cognitive-complexity.baseline.json'] = baselineJson([
        {
          id: 'rust:src/dup.rs::fn:f::{closure}',
          sites: { windows: [anchor, replacement].sort(compareLexically) },
        },
      ]);
      expectEqual(changed.run(), 1, 'a changed second site is refused');
      if (findingLines(changed, 'NEW').length !== 1 || findingLines(changed,
        'STALE').length !== 1) {
        throw new Error(
          `expected one NEW and one STALE, got ${JSON.stringify(changed.state.stderr)}`);
      }
    }],
    ['case 36: an addition with the same toolchain fails', () => {
      const id = 'rust:src/a.rs::heavy';
      const base = baselineJson([{ id, sites: { windows: [A12] } }]);
      const head = baselineJson([{ id, sites: { windows: [A12, B12] } }]);
      const fixture = baselineDiffFixture({ base, head, diffPaths: ['src/a.rs'] });
      expectEqual(fixture.run(), 1, 'an addition fails');
      if (!stderrText(fixture).includes(
        `Baseline grew without a toolchain refresh: ${id}#${B12} (windows)`)) {
        throw new Error(`expected the addition message, got ${stderrText(fixture)}`);
      }
    }],
    ['case 37: an addition with a higher toolchain and a .rs diff still fails', () => {
      const id = 'rust:src/a.rs::heavy';
      const base = baselineJson([{ id, sites: { windows: [A12] } }]);
      const head = baselineJson([{ id, sites: { windows: [A12, B12] } }], { toolchain: '1.97.2' });
      const fixture = baselineDiffFixture({ base, head, diffPaths: ['src/a.rs'] });
      expectEqual(fixture.run(), 1, 'a .rs change blocks the refresh exemption');
      if (!stderrText(fixture).includes('Baseline grew without a toolchain refresh:')) {
        throw new Error(`expected the addition message, got ${stderrText(fixture)}`);
      }
    }],
    ['case 38: a higher toolchain with no .rs diff is a toolchain refresh', () => {
      const id = 'rust:src/a.rs::heavy';
      const base = baselineJson([{ id, sites: { windows: [A12] } }]);
      const head = baselineJson([{ id, sites: { windows: [A12, B12] } }], { toolchain: '1.97.2' });
      const fixture = baselineDiffFixture({ base, head, diffPaths: ['docs/quality.md'] });
      expectEqual(fixture.run(), 0, 'the refresh exemption passes');
      if (!stdoutText(fixture).includes(
        'TOOLCHAIN REFRESH: 1.97.1 -> 1.97.2 (1 additions, 0 removals)')) {
        throw new Error(`expected the refresh line with counts, got ${stdoutText(fixture)}`);
      }
    }],
    ['case 39: a lower toolchain is not a refresh', () => {
      const id = 'rust:src/a.rs::heavy';
      const base = baselineJson([{ id, sites: { windows: [A12] } }], { toolchain: '1.97.2' });
      const head = baselineJson([{ id, sites: { windows: [A12, B12] } }], { toolchain: '1.97.1' });
      const fixture = baselineDiffFixture({ base, head, diffPaths: ['docs/quality.md'] });
      expectEqual(fixture.run(), 1, 'a downgrade fails');
      if (!stderrText(fixture).includes('Baseline grew without a toolchain refresh:')) {
        throw new Error(`expected the addition message, got ${stderrText(fixture)}`);
      }
    }],
    ['case 3527: exact historical inventory and independent guards', () => {
      const clone = (value) => structuredClone(value);
      const entries = HISTORICAL_3527_SITES.map(([id, anchor]) => ({ id, sites: {
        windows: [anchor], linux: [anchor], macos: [anchor],
      } }));
      const extra = { id: 'rust:src/3527-other.rs::old', note: { a: [1, 2] },
        sites: { windows: [A12] } };
      const document = (values) => JSON.parse(baselineJson(values));
      const base = document([...entries, extra].sort((a, b) => a.id.localeCompare(b.id)));
      // Use the same lexical ordering required by the parser, independent of locale.
      base.entries.sort((a, b) => compareLexically(a.id, b.id));
      base.toolchain = '1.98.1';
      const head = clone(base);
      head.entries = [clone(extra)];
      const paths = HISTORICAL_3527_PINS.map(([file]) => file);
      const tupleText = ({ id, anchor, platform }) => `${id}#${anchor} (${platform})`;
      const sameLines = (actual, expected, label) => expectEqual(
        JSON.stringify([...actual].sort(compareLexically)),
        JSON.stringify([...expected].sort(compareLexically)), label);
      const run = (name, { before = base, after = head, diff = [], working = paths,
        proof = {}, kind = 'blocked', exit = 1 } = {}) => {
        const fixture = baselineDiffFixture({ base: JSON.stringify(before),
          head: JSON.stringify(after), diffPaths: diff, workingFiles: working,
          historical3527: proof });
        const result = fixture.run();
        const historical = fixture.state.stdout.filter((line) =>
          line.startsWith('historical-cleanup#3527: '));
        const removals = historicalRemovalTuples(before, after);
        if (kind === 'positive') {
          expectEqual(result, 0, name);
          sameLines(historical.map((line) => line.slice('historical-cleanup#3527: '.length)),
            removals.map(tupleText), name + ' historical tuples');
          expectEqual(historical.length, 54, name + ' multiplicity');
          return;
        }
        expectEqual(result, exit, name);
        expectEqual(historical.length, 0, name + ' historical denial');
        expect3527Denial(fixture, name, { kind, removals, tupleText, sameLines, working, diff });
      };
      run('3527 exact S', { kind: 'positive' });
      for (let index = 0; index < entries.length; index += 1) {
        run3527EntryGuards(run, { base, head, entries, paths }, index);
      }
      const c2Base = clone(base);
      const first = c2Base.entries.find((e) => e.id === entries[0].id);
      const extraAnchor = otherAnchor(first.sites.windows[0]);
      first.sites.windows.push(extraAnchor);
      first.sites.windows.sort();
      const c2Head = clone(head);
      c2Head.entries.push({ id: first.id, sites: { windows: [extraAnchor] } });
      c2Head.entries.sort((a, b) => a.id < b.id ? -1 : 1);
      run('3527 C2-retained-extra-site', { before: c2Base, after: c2Head });
      const deletedExtra = clone(head);
      deletedExtra.entries = [];
      run('3527 extra untouched', { after: deletedExtra,
        working: [...paths, 'src/3527-other.rs'] });
      run('3527 C3-extra-ordinary', { after: deletedExtra, diff: ['src/3527-other.rs'] });
      for (const level of ['metadata', 'nonselected']) {
        for (const operation of ['changed', 'deleted', 'added']) {
          run3527Equality(run, { base, head, extra }, level, operation);
        }
      }
      const reorder = (value) => {
        if (Array.isArray(value)) return value.map(reorder);
        if (value !== null && typeof value === 'object') {
          return Object.fromEntries(
            Object.entries(value).reverse().map(([key, v]) => [key, reorder(v)]));
        }
        return value;
      };
      run('3527 key-order-only', { after: reorder(head), kind: 'positive' });
      const metadataChanged = clone(head);
      metadataChanged.capturedAt = '3527-changed';
      run('3527 Metadata-changed', { after: metadataChanged });
      const nonselectedChanged = clone(head);
      nonselectedChanged.entries[0].note.a = [2, 1];
      run('3527 Nonselected-changed', { after: nonselectedChanged });
      run('3527 baseline pin', { proof: { blobs: { [BASELINE_FILE + ':base']: 'bad' } } });
      for (const file of paths) {
        for (const position of ['base', 'head', 'workspace']) {
          run('3527 pin ' + file + position,
            { proof: { blobs: { [file + ':' + position]: 'bad' } } });
          run('3527 Git failure ' + file + position,
            { proof: { gitFailure: file + ':' + position } });
        }
        run('3527 unreadable ' + file, { proof: { readFailure: file } });
        run('3527 missing ' + file, { working: paths.filter((p) => p !== file) });
        run('3527 touched ' + file, { diff: [file] });
        // Isolate ordinary attribution when no other untouched tuple blocks step 7.
        run('3527 ordinary touched ' + file, { diff: paths, kind: 'ordinary', exit: 0 });
      }
      run('3527 ordinary gone', { working: [], kind: 'ordinary', exit: 0 });
      for (const [beforeVersion, afterVersion, kind, exit] of [
        ['1.99.0', '1.98.1', 'blocked', 1], ['1.98.1', '1.98.0', 'blocked', 1],
        ['1.98.1', '1.99.0', 'refresh', 0],
      ]) {
        run('3527 toolchain ' + beforeVersion + afterVersion, {
          before: { ...base, toolchain: beforeVersion },
          after: { ...head, toolchain: afterVersion },
          kind, exit,
        });
      }
      const growth = clone(head);
      growth.entries.push(clone(entries[0]));
      growth.entries.sort((a, b) => a.id < b.id ? -1 : 1);
      growth.entries.find((e) => e.id === entries[0].id).sites.windows = [extraAnchor];
      run('3527 equal-size swap', { after: growth, kind: 'growth' });
      growth.entries.find((e) => e.id === entries[0].id).sites.windows =
        [entries[0].sites.windows[0], extraAnchor].sort(compareLexically);
      run('3527 returned extra anchor', { after: growth, kind: 'growth' });
      run('3527 growth', { before: head, after: base, kind: 'growth' });
      run('3527 dormant', { before: head, kind: 'ordinary', exit: 0 });
    }],
    ['case 3319: only the pinned three-platform historical cleanup passes', () => {
      const entry = { id: HISTORICAL_3319_ID, sites: {
        windows: [HISTORICAL_3319_ANCHOR], linux: [HISTORICAL_3319_ANCHOR],
        macos: [HISTORICAL_3319_ANCHOR],
      } };
      const document = (entries, toolchain = '1.98.1') => baselineJson(entries, { toolchain });
      const options = { base: document([entry]), head: document([]),
        workingFiles: [HISTORICAL_3319_FILE], historical: {} };
      const positive = baselineDiffFixture(options);
      expectEqual(positive.run(), 0, 'exact historical cleanup');
      expectEqual(positive.state.stdout.filter((l) => l.startsWith('historical-cleanup#3319:'))
        .length, 3, 'three explicit historical tuples');
      const negatives = [
        ['one platform', { base: document([{ ...entry,
          sites: { windows: entry.sites.windows } }]) }],
        ['two platforms', { base: document([{ ...entry, sites: {
          windows: entry.sites.windows, linux: entry.sites.linux,
        } }]) }],
        ['partial removal', { head: document([{ ...entry,
          sites: { macos: entry.sites.macos } }]) }],
        ['wrong id', { base: document([{ ...entry, id: entry.id + '_other' }]) }],
        ['wrong anchor', { base: document([{ ...entry, sites: { ...entry.sites,
          linux: [A12],
        } }]) }],
        ['wrong count', { base: document([{ ...entry, sites: { ...entry.sites,
          linux: [HISTORICAL_3319_ANCHOR, HISTORICAL_3319_ANCHOR],
        } }]) }],
        ['baseline pin', { historical: { baselineBlob: '0'.repeat(40) } }],
        ['base source pin', { historical: { baseBlob: '0'.repeat(40) } }],
        ['head source pin', { historical: { headBlob: '0'.repeat(40) } }],
        ['dirty workspace', { historical: { workspaceBlob: '0'.repeat(40) } }],
        ['read failure', { historical: { readError: true } }],
        ['Git failure', { historical: { gitError: true } }],
        ['base toolchain', { base: document([entry], '1.98.0'),
          diffPaths: ['src/unrelated.rs'] }],
        ['head toolchain', { head: document([], '1.98.0') }],
        ['addition', { head: document([{ id: 'rust:src/other.rs::new',
          sites: { windows: [A12] } }]) }],
        ['equal-size swap', { head: document([{ ...entry, sites: {
          windows: [A12], linux: [A12], macos: [A12],
        } }]) }],
        ['returned anchor', { head: document([{ ...entry, sites: {
          ...entry.sites, windows: [HISTORICAL_3319_ANCHOR, A12],
        } }]) }],
        ['unrelated untouched removal', { base: document([entry,
          { id: 'rust:src/other.rs::old', sites: { windows: [A12] } }]),
          workingFiles: [HISTORICAL_3319_FILE, 'src/other.rs'] }],
      ];
      for (const [name, override] of negatives) {
        expectEqual(baselineDiffFixture({ ...options, ...override }).run(), 1, name);
      }
      const changed = baselineDiffFixture({ ...options,
        diffPaths: [HISTORICAL_3319_FILE], historical: { gitError: true } });
      expectEqual(changed.run(), 0, 'ordinary touched shrink still works without historical proof');
      if (stdoutText(changed).includes('historical-cleanup#3319:')) {
        throw new Error('touched source must never receive historical exemption');
      }
      const gone = baselineDiffFixture({ ...options, workingFiles: [] });
      expectEqual(gone.run(), 0, 'ordinary gone shrink still works');
      if (stdoutText(gone).includes('historical-cleanup#3319:')) {
        throw new Error('missing source must never receive historical exemption');
      }
      const dormant = baselineDiffFixture({ ...options, base: document([]), head: document([]),
        historical: { gitError: true } });
      expectEqual(dormant.run(), 0, 'predicate dormant after cleanup leaves base');
    }],
    ['case 40: removals are credible only when their file is touched or gone', () => {
      const id = 'rust:src/a.rs::heavy';
      const base = baselineJson([{ id, sites: { windows: [A12, B12] } }]);
      const head = baselineJson([{ id, sites: { windows: [A12] } }]);
      const touched = baselineDiffFixture({ base, head, diffPaths: ['src/a.rs'],
        workingFiles: ['src/a.rs'] });
      expectEqual(touched.run(), 0, 'a touched-file removal passes');
      if (!stdoutText(touched).includes(`baseline removal accepted: ${id}#${B12} (windows)`)) {
        throw new Error(`expected the removal record, got ${stdoutText(touched)}`);
      }
      const untouched = baselineDiffFixture({ base, head, diffPaths: [],
        workingFiles: ['src/a.rs'] });
      expectEqual(untouched.run(), 1, 'an untouched-file removal fails');
      if (!stderrText(untouched).includes(
        `Baseline entry removed without touching its file: ${id}`)) {
        throw new Error(`expected the removal failure, got ${stderrText(untouched)}`);
      }
      const gone = baselineDiffFixture({ base, head, diffPaths: [], workingFiles: [] });
      expectEqual(gone.run(), 0, 'a removal whose file is gone passes');
    }],
    ['case 3965a: a removal is credited to the out-of-line module file that holds it', () => {
      const id = 'rust:src/a.rs::mod:tests::heavy';
      const base = baselineJson([{ id, sites: { windows: [A12] } }]);
      const head = baselineJson([]);
      const sources = {
        'src/a.rs': '#[cfg(test)]\nmod tests;\n',
        'src/a/tests.rs': 'mod frozen; // mod ignored;\n#[path = "../extra.rs"]\nmod extra;\n'
          + '#[path = "../scoped.rs"]\n#[cfg(unix)]\npub(in crate::a) mod scoped;\n',
        'src/a/tests/frozen/mod.rs': 'fn heavy() {}\n',
      };
      const children = [
        'src/a/tests.rs', 'src/a/tests/frozen/mod.rs', 'src/extra.rs', 'src/scoped.rs',
      ];
      const workingFiles = ['src/a.rs', ...children];
      for (const touched of children) {
        const diffPaths = [touched];
        const run = baselineDiffFixture({ base, head, sources, workingFiles, diffPaths });
        expectEqual(run.run(), 0, `a removal passes when ${touched} is touched`);
        if (!stdoutText(run).includes(`baseline removal accepted: ${id}#${A12} (windows)`)) {
          throw new Error(`expected the removal record, got ${stdoutText(run)}`);
        }
      }
    }],
    ['case 3965b: a removal whose real file is untouched still fails', () => {
      const id = 'rust:src/a.rs::mod:tests::heavy';
      const base = baselineJson([{ id, sites: { windows: [A12] } }]);
      const head = baselineJson([]);
      const sources = {
        'src/a.rs': 'mod tests;\nmod other;\n',
        'src/a/tests.rs': 'fn heavy() {}\n',
        'src/a/other.rs': '',
      };
      const workingFiles = ['src/a.rs', 'src/a/tests.rs', 'src/a/other.rs', 'src/b.rs'];
      for (const diffPaths of [[], ['src/a/other.rs', 'src/b.rs']]) {
        const run = baselineDiffFixture({ base, head, sources, workingFiles, diffPaths });
        expectEqual(run.run(), 1, `an untouched real file fails with [${diffPaths}]`);
        if (!stderrText(run).includes(`Baseline entry removed without touching its file: ${id}`)) {
          throw new Error(`expected the removal failure, got ${stderrText(run)}`);
        }
      }
    }],
    ['case 41: a base ref without a baseline is adoption', () => {
      const id = 'rust:src/a.rs::heavy';
      const head = baselineJson([{ id, sites: { windows: [A12] } }]);
      const fixture = baselineDiffFixture({ base: null, head });
      expectEqual(fixture.run(), 0, 'adoption passes');
      if (!stdoutText(fixture).includes(
        'ADOPTION: no baseline in origin/main; this pull request introduces it')) {
        throw new Error(`expected the adoption line, got ${stdoutText(fixture)}`);
      }
    }],
    ['case 42: a base ref read failure, an invalid head, an invalid base and a vanished head are CONFIG', () => {
      const id = 'rust:src/a.rs::heavy';
      const valid = baselineJson([{ id, sites: { windows: [A12] } }]);
      const invalid = baselineJson([{ id, sites: { windows: [B12, A12] } }]);
      const failed = baselineDiffFixture({
        base: valid,
        head: valid,
        showFailure: new GitError('fatal: bad object origin/nope', false),
      });
      expectEqual(failed.run(), 1, 'a non-missing git failure is CONFIG');
      if (!stderrText(failed).includes('CONFIG')) throw new Error(
        `expected CONFIG, got ${stderrText(failed)}`);
      const badHead = baselineDiffFixture({ base: valid, head: invalid });
      expectEqual(badHead.run(), 1, 'an invalid head is CONFIG');
      if (!stderrText(badHead).includes('CONFIG')) throw new Error(
        `expected CONFIG, got ${stderrText(badHead)}`);
      const badBase = baselineDiffFixture({ base: invalid, head: valid });
      expectEqual(badBase.run(), 1, 'an invalid base is CONFIG');
      if (!stderrText(badBase).includes('CONFIG')) throw new Error(
        `expected CONFIG, got ${stderrText(badBase)}`);
      const headGone = baselineDiffFixture({ base: valid, head: null });
      expectEqual(headGone.run(), 1, 'a head without the baseline is CONFIG');
      if (!stderrText(headGone).includes('CONFIG')) throw new Error(
        `expected CONFIG, got ${stderrText(headGone)}`);
    }],
    ['case 43: a new platform key, an added anchor and an untouched-file removal all fail', () => {
      const id = 'rust:src/a.rs::heavy';
      const platformKey = baselineDiffFixture({
        base: baselineJson([{ id, sites: { windows: [A12] } }]),
        head: baselineJson([{ id, sites: { windows: [A12], linux: [B12] } }]),
        diffPaths: ['src/a.rs'],
      });
      expectEqual(platformKey.run(), 1, 'a new platform key fails');
      if (!stderrText(platformKey).includes(
        `Baseline grew without a toolchain refresh: ${id}#${B12} (linux)`)) {
        throw new Error(`expected the linux addition, got ${stderrText(platformKey)}`);
      }
      const addedAnchor = baselineDiffFixture({
        base: baselineJson([{ id, sites: { windows: [A12] } }]),
        head: baselineJson([{ id, sites: { windows: [A12, B12] } }]),
        diffPaths: ['src/a.rs'],
      });
      expectEqual(addedAnchor.run(), 1, 'an added anchor fails');
      if (!stderrText(addedAnchor).includes(
        `Baseline grew without a toolchain refresh: ${id}#${B12} (windows)`)) {
        throw new Error(`expected the windows addition, got ${stderrText(addedAnchor)}`);
      }
      const removedAnchor = baselineDiffFixture({
        base: baselineJson([{ id, sites: { windows: [A12, B12] } }]),
        head: baselineJson([{ id, sites: { windows: [A12] } }]),
        diffPaths: [],
        workingFiles: ['src/a.rs'],
      });
      expectEqual(removedAnchor.run(), 1, 'an untouched-file removal fails');
      if (!stderrText(removedAnchor).includes(
        `Baseline entry removed without touching its file: ${id}`)) {
        throw new Error(`expected the removal failure, got ${stderrText(removedAnchor)}`);
      }
    }],
    ['case 44: the three-platform merge unions by id into one sorted baseline', () => {
      const sharedId = 'rust:src/shared.rs::heavy';
      const windowsOnlyId = 'rust:src/win.rs::heavy';
      const files = {
        'windows.json': emissionDocument({
          platform: 'windows',
          entries: [
            { id: sharedId, anchors: [A12, B12] },
            { id: windowsOnlyId, anchors: [C12] },
          ],
        }),
        'linux.json': emissionDocument({
          platform: 'linux',
          entries: [{ id: sharedId, anchors: [B12, C12] }],
        }),
        'macos.json': emissionDocument({
          platform: 'macos',
          entries: [{ id: sharedId, anchors: [A12] }],
        }),
      };
      const fixture = mergeFixture({ files });
      expectEqual(fixture.run(['windows.json', 'linux.json', 'macos.json']), 0,
        'three platforms merge');
      const text = fixture.state.writes.get('merged.baseline.json');
      if (text === undefined) throw new Error('the merge wrote nothing');
      const document = JSON.parse(text);
      expectEqual(document.version, 1, 'version');
      expectEqual(document.issue, 2234, 'issue');
      expectEqual(document.threshold, 25, 'threshold');
      expectEqual(document.toolchain, MERGE_TOOLCHAIN, 'toolchain');
      expectEqual(document.capturedFrom, MERGE_COMMIT, 'capturedFrom');
      expectEqual(document.capturedAt, '2026-03-04T05:06:07.000Z', 'capturedAt');
      if (
        document.entries.length !== 2
        || document.entries[0].id !== sharedId
        || document.entries[1].id !== windowsOnlyId
      ) {
        throw new Error(`expected the shared id first, got ${JSON.stringify(document.entries)}`);
      }
      const shared = document.entries[0];
      expectEqual(JSON.stringify(shared.sites.windows), JSON.stringify([A12, B12]),
        'windows anchors');
      expectEqual(JSON.stringify(shared.sites.linux), JSON.stringify([B12, C12]), 'linux anchors');
      expectEqual(JSON.stringify(shared.sites.macos), JSON.stringify([A12]), 'macos anchors');
      const windowsOnly = document.entries[1];
      expectEqual(JSON.stringify(Object.keys(windowsOnly.sites)), JSON.stringify(['windows']),
        'windows-only keys');
    }],
    ['case 45: merge refuses duplicates, a missing platform, a short input list and version mismatches', () => {
      const windows = emissionDocument({ platform: 'windows', entries: [] });
      const linux = emissionDocument({ platform: 'linux', entries: [] });
      const macos = emissionDocument({ platform: 'macos', entries: [] });
      const duplicate = mergeFixture({ files: { 'w1.json': windows, 'w2.json': windows,
        'm.json': macos } });
      expectEqual(duplicate.run(['w1.json', 'w2.json', 'm.json']), 1, 'a duplicate platform fails');
      if (!stderrText(duplicate).includes('CONFIG')) throw new Error(
        `expected CONFIG, got ${stderrText(duplicate)}`);
      const missing = mergeFixture({ files: {
        'n.json': JSON.stringify({ commit: MERGE_COMMIT, rustcVersion: MERGE_TOOLCHAIN,
          entries: [] }),
        'l.json': linux,
        'm.json': macos,
      } });
      expectEqual(missing.run(['n.json', 'l.json', 'm.json']), 1, 'a missing platform fails');
      if (!stderrText(missing).includes('CONFIG')) throw new Error(
        `expected CONFIG, got ${stderrText(missing)}`);
      const single = mergeFixture({ files: { 'w.json': windows } });
      expectEqual(single.run(['w.json']), 1, 'one input fails');
      if (!stderrText(single).includes('CONFIG')) throw new Error(
        `expected CONFIG, got ${stderrText(single)}`);
      const commitMismatch = mergeFixture({ files: {
        'w.json': emissionDocument({ platform: 'windows', entries: [], commit: 'a'.repeat(40) }),
        'l.json': linux,
        'm.json': macos,
      } });
      expectEqual(commitMismatch.run(['w.json', 'l.json', 'm.json']), 1, 'a commit mismatch fails');
      if (!stderrText(commitMismatch).includes('CONFIG')) throw new Error(
        `expected CONFIG, got ${stderrText(commitMismatch)}`);
      const versionMismatch = mergeFixture({ files: {
        'w.json': emissionDocument({ platform: 'windows', entries: [], rustcVersion: '1.97.2' }),
        'l.json': linux,
        'm.json': macos,
      } });
      expectEqual(versionMismatch.run(['w.json', 'l.json', 'm.json']), 1,
        'a rustcVersion mismatch fails');
      if (!stderrText(versionMismatch).includes('CONFIG')) throw new Error(
        `expected CONFIG, got ${stderrText(versionMismatch)}`);
    }],
    ['case 67: --merge rejects two inputs and accepts the three platforms', () => {
      const windows = emissionDocument({ platform: 'windows',
        entries: [{ id: 'rust:src/w.rs::heavy', anchors: [A12] }] });
      const linux = emissionDocument({ platform: 'linux', entries: [{ id: 'rust:src/l.rs::heavy',
        anchors: [B12] }] });
      const macos = emissionDocument({ platform: 'macos', entries: [{ id: 'rust:src/m.rs::heavy',
        anchors: [C12] }] });
      const two = mergeFixture({ files: { 'w.json': windows, 'l.json': linux } });
      expectEqual(two.run(['w.json', 'l.json']), 1, 'two inputs fail');
      if (!stderrText(two).includes('CONFIG')) throw new Error(
        `expected CONFIG, got ${stderrText(two)}`);
      const three = mergeFixture({ files: { 'w.json': windows, 'l.json': linux,
        'm.json': macos } });
      expectEqual(three.run(['w.json', 'l.json', 'm.json']), 0, 'three platforms pass');
      const text = three.state.writes.get('merged.baseline.json');
      if (text === undefined) throw new Error('the three-platform merge wrote nothing');
      const document = JSON.parse(text);
      if (document.entries.length !== 3) {
        throw new Error(`expected three entries, got ${JSON.stringify(document.entries)}`);
      }
    }],
    ['case 68: the probe classifier prints a histogram and one verdict', () => {
      const first = expectProbe({
        capture: jsonl(
          messageRecord({ file: 'src/a.rs', line: 1, column: 1, slice: 'x', message: 'a warning',
            level: 'warning' }),
          buildFinished(true),
        ),
        probeExit: 0,
        expected: 'SHAPE_A',
      });
      if (stdoutText(first) !== 'SHAPE_A') {
        throw new Error(
          `expected only the verdict line, got ${JSON.stringify(first.state.stdout)}`);
      }
      expectProbe({
        capture: jsonl(
          cognitiveRecord({ file: 'src/a.rs', line: 1, column: 1, slice: 'heavy' }),
          cognitiveRecord({ file: 'src/a.rs', line: 5, column: 1, slice: 'heavy' }),
          buildFinished(false),
        ),
        probeExit: 101,
        expected: 'SHAPE_A',
        histogram: ['clippy::cognitive_complexity 2'],
      });
      expectProbe({
        capture: jsonl(
          cognitiveRecord({ file: 'src/a.rs', line: 1, column: 1, slice: 'heavy' }),
          probeRecord({ code: 'clippy::too_many_lines' }),
          buildFinished(false),
        ),
        probeExit: 101,
        expected: 'SHAPE_B',
        histogram: ['clippy::cognitive_complexity 1', 'clippy::too_many_lines 1'],
      });
      expectProbe({
        capture: jsonl(
          cognitiveRecord({ file: 'src/a.rs', line: 1, column: 1, slice: 'heavy' }),
          probeRecord({ code: 'unused_variables' }),
          buildFinished(false),
        ),
        probeExit: 101,
        expected: 'SHAPE_B',
        histogram: ['clippy::cognitive_complexity 1', 'unused_variables 1'],
      });
      expectProbe({
        capture: jsonl(probeRecord(), buildFinished(false)),
        probeExit: 101,
        expected: 'STOP',
        histogram: ['<rustc> 1'],
      });
      expectProbe({
        capture: jsonl(probeRecord({ code: 'E0308' }), buildFinished(false)),
        probeExit: 101,
        expected: 'STOP',
        histogram: ['<rustc> 1'],
      });
      expectProbe({ capture: jsonl(buildFinished(false)), probeExit: 101, expected: 'STOP' });
      expectProbe({
        capture: jsonl(probeRecord({ code: 'clippy::too_many_lines' })),
        probeExit: 101,
        expected: 'STOP',
      });
      expectProbe({
        capture: jsonl(probeRecord({ code: 'clippy::too_many_lines' })),
        probeExit: 0,
        expected: 'STOP',
      });
      expectProbe({ capture: jsonl(buildFinished(false)), probeExit: 0, expected: 'STOP' });
      expectProbe({
        capture: jsonl(
          probeRecord({ code: 'clippy::too_many_lines' }),
          probeRecord({ code: 'unused_variables' }),
          buildFinished(false),
        ),
        probeExit: 101,
        expected: 'SHAPE_B',
        histogram: ['clippy::too_many_lines 1', 'unused_variables 1'],
      });
    }],
    ['case 71: one intact capture read by --capture and --classify-probe', () => {
      const capture = jsonl(probeRecord({ code: 'clippy::too_many_lines' }), buildFinished(false));
      const captureRun = captureFixture({ capture, workspace: {} });
      expectEqual(captureRun.run(), 1, '--capture refuses success false with a zero exit');
      if (!stderrText(captureRun).includes('CAPTURE')) {
        throw new Error(`expected CAPTURE from --capture, got ${stderrText(captureRun)}`);
      }
      const probeRun = probeFixture({ capture });
      expectEqual(probeRun.run(101), 0, '--classify-probe reads the same capture as SHAPE_B');
      if (!probeRun.state.stdout.includes('SHAPE_B')) {
        throw new Error(`expected SHAPE_B, got ${JSON.stringify(probeRun.state.stdout)}`);
      }
    }],
    ['case 77: an equal-length anchor swap is one addition, not a pass', () => {
      const id = 'rust:src/a.rs::heavy';
      const fixture = baselineDiffFixture({
        base: baselineJson([{ id, sites: { windows: [A12, B12] } }]),
        head: baselineJson([{ id, sites: { windows: [A12, C12] } }]),
        diffPaths: ['src/a.rs'],
      });
      expectEqual(fixture.run(), 1, 'R-C1 is closed at the ratchet');
      if (!stderrText(fixture).includes(
        `Baseline grew without a toolchain refresh: ${id}#${C12} (windows)`)) {
        throw new Error(`expected ${C12} named as the addition, got ${stderrText(fixture)}`);
      }
    }],
    ['case 78: shrinking one of two identical anchors passes; unsorted and malformed heads are CONFIG', () => {
      const id = 'rust:src/a.rs::heavy';
      const duplicate = baselineDiffFixture({
        base: baselineJson([{ id, sites: { windows: [A12, A12] } }]),
        head: baselineJson([{ id, sites: { windows: [A12] } }]),
        diffPaths: ['src/a.rs'],
      });
      expectEqual(duplicate.run(), 0, 'a duplicate-anchor shrink passes');
      const unsorted = baselineDiffFixture({
        base: baselineJson([{ id, sites: { windows: [A12] } }]),
        head: baselineJson([{ id, sites: { windows: [B12, A12] } }]),
        diffPaths: ['src/a.rs'],
      });
      expectEqual(unsorted.run(), 1, 'an unsorted head is CONFIG');
      if (!stderrText(unsorted).includes('CONFIG')) throw new Error(
        `expected CONFIG, got ${stderrText(unsorted)}`);
      const malformed = baselineDiffFixture({
        base: baselineJson([{ id, sites: { windows: [A12] } }]),
        head: baselineJson([{ id, sites: { windows: ['ZZZZZZZZZZZZ'] } }]),
        diffPaths: ['src/a.rs'],
      });
      expectEqual(malformed.run(), 1, 'a malformed anchor head is CONFIG');
      if (!stderrText(malformed).includes('CONFIG')) throw new Error(
        `expected CONFIG, got ${stderrText(malformed)}`);
    }],
    ['case 4445: the workspace root loses only its trailing slashes, in linear time', () => {
      expectEqual(normaliseCapturePath('C:/w/src/a.rs', 'C:/w//'), 'src/a.rs', 'trailing //');
      expectEqual(normaliseCapturePath('C:/w/src/a.rs', 'C:\\w\\'), 'src/a.rs', 'trailing \\');
      const longRoot = `${'/'.repeat(100_000)}x`;
      let threw = false;
      try {
        normaliseCapturePath('/y/a.rs', longRoot);
      } catch (error) {
        threw = error instanceof CaptureError;
      }
      expectEqual(threw, true, 'a long run of slashes not at the end');
    }],
  ];
}

function selfTest({ stdout, stderr }) {
  const cases = selfTestCases();
  const failures = [];
  for (const [name, run] of cases) {
    try {
      run();
    } catch (error) {
      failures.push(`${name}: ${error instanceof Error ? error.message : String(error)}`);
    }
  }
  if (failures.length > 0) {
    for (const failure of failures) stderr(
      `check-cognitive-complexity self-test failed: ${failure}`);
    return 1;
  }
  stdout(`check-cognitive-complexity self-test passed (${cases.length} cases; scan-contract-v2)`);
  return 0;
}

if (isMain(import.meta.url)) process.exitCode = main(process.argv.slice(2));
