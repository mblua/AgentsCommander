const { after, test } = require('node:test');
const assert = require('node:assert/strict');
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const root = fs.mkdtempSync(path.join(os.tmpdir(), 'ac4583-'));
const ac = path.join(root, '.ac');
const hooks = path.join(ac, 'room-test', '__agent_t', '.claude', 'hooks');
const matrix = path.join(ac, '_agent_t');
fs.mkdirSync(hooks, { recursive: true });
fs.mkdirSync(matrix, { recursive: true });
const source = path.join(__dirname, '..', 'docs', 'integrations', 'rtk', 'claude', 'hooks');
const HOOKS = ['ac_rtk_shared.js', 'ac_rtk_claude_Bash.js', 'ac_rtk_claude_PowerShell.js',
  'ac_rtk_claude_Tools.js'];
for (const name of HOOKS) {
  fs.copyFileSync(path.join(source, name), path.join(hooks, name));
}
const { NAG } = require(path.join(hooks, 'ac_rtk_shared.js'));
const FILTER = `exec 2> >(grep --line-buffered -v '${NAG}' >&2)\n`;
after(() => fs.rmSync(root, { recursive: true, force: true }));

function run(tool, command) {
  const result = spawnSync(process.execPath, [path.join(hooks, `ac_rtk_claude_${tool}.js`)], {
    input: JSON.stringify({ tool_input: { command, description: 'd' } }),
    encoding: 'utf8',
    timeout: 20000,
  });
  assert.ifError(result.error);
  assert.equal(result.status, 0, result.stderr);
  return result.stdout;
}

for (const tool of ['Bash', 'PowerShell']) {
  test(`${tool} rewrites without deciding permission and preserves other input`, () => {
    const output = JSON.parse(run(tool, 'rtk git status'));
    const specific = output.hookSpecificOutput;
    assert.equal(specific.hookEventName, 'PreToolUse');
    assert.equal(Object.hasOwn(specific, 'permissionDecision'), false);
    assert.equal(Object.hasOwn(specific, 'permissionDecisionReason'), false);
    assert.deepEqual(specific.updatedInput, {
      command: (tool === 'Bash' ? FILTER : '') + 'rtk git status',
      description: 'd',
    });
  });
}

test('Bash leaves a builtin untouched and logs exactly one ignored command', () => {
  assert.equal(run('Bash', 'cd x'), '');
  const log = fs.readFileSync(path.join(matrix, 'rtk-ignored-tools-claude.md'), 'utf8');
  assert.match(log, /^\d{8}_\d{6} Bash: cd x\r?\n$/);
});

function runTools(event, home, temp) {
  const result = spawnSync(process.execPath, [path.join(hooks, 'ac_rtk_claude_Tools.js')], {
    input: JSON.stringify({ hook_event_name: event, tool_name: 'Read', tool_use_id: 'call-1' }),
    encoding: 'utf8',
    timeout: 20000,
    env: { ...process.env, HOME: home, USERPROFILE: home, TMPDIR: temp, TEMP: temp, TMP: temp,
      RTK_DB_PATH: '' },
  });
  assert.ifError(result.error);
  assert.deepEqual([result.status, result.stdout, result.stderr], [0, '', '']);
}

test('Tools keeps its marks in the home folder and nothing in the shared temp folder', () => {
  const home = path.join(root, 'home');
  const temp = path.join(root, 'temp');
  const shared = path.join(temp, 'ac-rtk-claude-tools');
  fs.mkdirSync(home);
  fs.mkdirSync(shared, { recursive: true });
  const foreign = path.join(shared, 'foreign');
  fs.writeFileSync(foreign, 'x');
  const old = new Date(Date.now() - 3 * 60 * 60 * 1000);
  fs.utimesSync(foreign, old, old);

  const marks = path.join(home, '.cache', 'ac-rtk-claude-tools');
  runTools('PreToolUse', home, temp);
  assert.deepEqual(fs.readdirSync(marks), ['call-1']);
  if (process.platform !== 'win32') assert.equal(fs.statSync(marks).mode & 0o777, 0o700);
  assert.deepEqual(fs.readdirSync(shared), ['foreign']);

  fs.writeFileSync(path.join(marks, 'stale'), '1');
  fs.utimesSync(path.join(marks, 'stale'), old, old);
  runTools('PostToolUse', home, temp);
  assert.deepEqual(fs.readdirSync(marks), ['stale']);
  runTools('PreToolUse', home, temp);
  assert.deepEqual(fs.readdirSync(marks), ['call-1']);
});
