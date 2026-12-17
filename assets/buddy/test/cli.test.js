'use strict';

const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawnSync } = require('node:child_process');

const ROOT = path.join(__dirname, '..');

function freshHome(t) {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), 'buddy-cli-'));
  t.after(() => fs.rmSync(home, { recursive: true, force: true }));
  return home;
}

function run(home, script, args = [], input = '') {
  const result = spawnSync(process.execPath, [path.join(ROOT, script), ...args], {
    input,
    env: { ...process.env, CLAUDE_BUDDY_HOME: home, SQUEEZ_DIR: path.join(home, 'no-squeez') },
    encoding: 'utf8',
  });
  assert.strictEqual(result.status, 0, result.stderr);
  return result.stdout;
}

const readState = (home) => JSON.parse(fs.readFileSync(path.join(home, 'state.json'), 'utf8'));

test('card shows the mood and the achievement count', (t) => {
  const home = freshHome(t);
  const out = run(home, 'buddy-cli.js', ['card']);
  assert.match(out, /Mood: (focused|tired)/);
  assert.match(out, /Achievements: 0\/12/);
});

test('stats lists unlocked and locked achievements', (t) => {
  const home = freshHome(t);
  run(home, 'buddy-cli.js', ['card']);
  const state = readState(home);
  state.achievements = { 'first-commit': '2026-12-16' };
  fs.writeFileSync(path.join(home, 'state.json'), JSON.stringify(state));
  const out = run(home, 'buddy-cli.js', ['stats']);
  assert.match(out, /\[x\] First commit .*2026-12-16/);
  assert.match(out, /\[ \] Red to green: Turn a failing suite green/);
});

test('pet counts toward Spoiled and the tenth pet unlocks it', (t) => {
  const home = freshHome(t);
  let out = '';
  for (let i = 0; i < 10; i++) out = run(home, 'buddy-cli.js', ['pet']);
  assert.strictEqual(readState(home).counters.pets, 10);
  assert.match(out, /Achievement: Spoiled/);
  assert.ok(readState(home).achievements['pets-10']);
});

test('session start counts sessions and active days once per day, and clears the mood', (t) => {
  const home = freshHome(t);
  run(home, 'hooks/session-start.js', [], '{}');
  run(home, 'hooks/session-start.js', [], '{}');
  const state = readState(home);
  assert.strictEqual(state.counters.sessions, 2);
  assert.strictEqual(state.counters.daysActive, 1, 'the hatch day counts once');
  assert.deepStrictEqual(state.recentEvents, []);
  assert.ok(Number.isFinite(state.sessionStartedAt));
});

test('status line shows rank and XP under the duck instead of name and mood', (t) => {
  const home = freshHome(t);
  run(home, 'buddy-cli.js', ['card']);
  const result = spawnSync(process.execPath, [path.join(ROOT, 'statusline/statusline.js')], {
    input: '{}',
    env: { ...process.env, CLAUDE_BUDDY_HOME: home, SQUEEZ_DIR: path.join(home, 'no-squeez'), NO_COLOR: '1', COLUMNS: '120' },
    encoding: 'utf8',
  });
  assert.strictEqual(result.status, 0, result.stderr);
  const lines = result.stdout.trimEnd().split('\n');
  assert.match(lines[lines.length - 1], /Common III · XP 0\s*$/);
  assert.doesNotMatch(result.stdout, /Duck|Pato|focused|tired/);
});
