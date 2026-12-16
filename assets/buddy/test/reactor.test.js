'use strict';

const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawnSync } = require('node:child_process');
const { react, COOLDOWN_MS } = require('../lib/reactor');
const { POOLS } = require('../lib/reaction-pools');

// Fixed local-time instants built from components, so the hour is the same in
// every time zone the suite runs in.
const AFTERNOON = new Date(2026, 11, 16, 15, 0, 0);
const NIGHT = new Date(2026, 11, 16, 2, 0, 0);
const always = () => 0;

const baseState = () => ({ name: 'Pato', squeez: { lifetimeNetSaved: 0 } });

test('an event writes a bubble line and a timestamp', () => {
  const state = { ...baseState(), achievements: { 'merge-conflict': '2026-01-01' } };
  react(state, { event: 'merge-conflict', now: AFTERNOON, lang: 'en', random: always });
  assert.ok(POOLS.en['merge-conflict'].includes(state.lastComment));
  assert.strictEqual(state.lastCommentAt, AFTERNOON.getTime());
  assert.deepStrictEqual(state.recentEvents.map((e) => e.type), ['merge-conflict']);
});

test('cooldown keeps a second ordinary reaction from replacing the first', () => {
  const state = baseState();
  react(state, { event: 'commit', now: AFTERNOON, lang: 'en', random: always });
  const first = state.lastComment;
  const soon = new Date(AFTERNOON.getTime() + COOLDOWN_MS - 1000);
  react(state, { event: 'error', now: soon, lang: 'en', random: always });
  assert.strictEqual(state.lastComment, first);
  const later = new Date(AFTERNOON.getTime() + COOLDOWN_MS + 1000);
  react(state, { event: 'error', now: later, lang: 'en', random: always });
  assert.notStrictEqual(state.lastComment, first);
});

test('an unlock speaks over the cooldown and is stored with its date', () => {
  const state = baseState();
  react(state, { event: 'error', now: AFTERNOON, lang: 'pt-BR', random: always });
  react(state, { event: 'commit', now: new Date(AFTERNOON.getTime() + 1000), lang: 'pt-BR', random: always });
  assert.match(state.lastComment, /Conquista: Primeiro commit/);
  assert.ok(state.achievements['first-commit']);
  assert.strictEqual(state.counters.commits, 1);
});

test('several unlocks at once name the first and count the rest', () => {
  const state = baseState();
  state.squeez.lifetimeNetSaved = 17_000_000;
  react(state, { event: null, now: AFTERNOON, lang: 'en', random: always });
  assert.strictEqual(state.lastComment, 'Achievement: Penny pincher (+1)');
});

test('activity between midnight and 5am counts for night owl', () => {
  const state = baseState();
  react(state, { event: null, now: NIGHT, lang: 'en', random: always });
  assert.strictEqual(state.counters.lateNight, 1);
  assert.ok(state.achievements['night-owl']);
});

test('no event and nothing unlocked leaves the bubble alone', () => {
  const state = baseState();
  react(state, { event: null, now: AFTERNOON, lang: 'en', random: always });
  assert.strictEqual(state.lastComment, undefined);
});

test('the PostToolUse hook reacts to a real merge conflict output', (t) => {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), 'buddy-react-'));
  t.after(() => fs.rmSync(home, { recursive: true, force: true }));
  const hook = path.join(__dirname, '..', 'hooks', 'post-tool-use.js');
  const result = spawnSync(process.execPath, [hook], {
    input: JSON.stringify({
      session_id: 's1',
      tool_name: 'Bash',
      tool_input: { command: 'git merge feat' },
      tool_response: { stdout: 'CONFLICT (content): Merge conflict in a.js', stderr: '' },
    }),
    env: {
      ...process.env,
      CLAUDE_BUDDY_HOME: home,
      CLAUDE_BUDDY_RANDOM: '0',
      SQUEEZ_DIR: path.join(home, 'no-squeez'),
    },
    encoding: 'utf8',
  });
  assert.strictEqual(result.status, 0, result.stderr);
  const state = JSON.parse(fs.readFileSync(path.join(home, 'state.json'), 'utf8'));
  // First conflict ever: the unlock speaks over the ordinary reaction.
  assert.strictEqual(state.lastComment, 'Achievement: Conflict survivor');
  assert.strictEqual(state.counters.mergeConflicts, 1);
  assert.ok(state.achievements['merge-conflict']);
});
