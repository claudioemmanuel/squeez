'use strict';

const test = require('node:test');
const assert = require('node:assert');
const {
  ACHIEVEMENTS,
  newlyUnlocked,
  countEvent,
  achievementName,
  EMPTY_COUNTERS,
} = require('../lib/achievements');

test('a counter crossing its threshold unlocks exactly that achievement', () => {
  const counters = { ...EMPTY_COUNTERS, commits: 1 };
  assert.deepStrictEqual(newlyUnlocked({ counters, savedTokens: 0, unlocked: {} }), ['first-commit']);
});

test('already unlocked achievements are not returned again', () => {
  const counters = { ...EMPTY_COUNTERS, commits: 1 };
  assert.deepStrictEqual(newlyUnlocked({ counters, savedTokens: 0, unlocked: { 'first-commit': '2026-12-16' } }), []);
});

test('squeez savings unlock the saver achievements', () => {
  const ids = newlyUnlocked({ counters: EMPTY_COUNTERS, savedTokens: 17_000_000, unlocked: {} });
  assert.deepStrictEqual(ids, ['saver-1m', 'saver-10m']);
});

test('countEvent maps reaction events to counters', () => {
  const counters = { ...EMPTY_COUNTERS };
  countEvent(counters, 'commit');
  countEvent(counters, 'suite-recovered');
  countEvent(counters, 'merge-conflict');
  countEvent(counters, 'test-fail');
  const before = { ...counters };
  countEvent(counters, 'push');
  assert.deepStrictEqual(counters, before, 'push has no counter');
  assert.strictEqual(counters.commits, 1);
  assert.strictEqual(counters.suitesRecovered, 1);
  assert.strictEqual(counters.mergeConflicts, 1);
  assert.strictEqual(counters.testsFailed, 1);
});

test('every achievement has a unique id and a name in both languages', () => {
  const ids = ACHIEVEMENTS.map((a) => a.id);
  assert.strictEqual(new Set(ids).size, ids.length);
  for (const a of ACHIEVEMENTS) {
    assert.ok(achievementName(a.id, 'en'));
    assert.ok(achievementName(a.id, 'pt-BR'));
    assert.notStrictEqual(achievementName(a.id, 'en'), a.id);
  }
});

test('achievements never grant XP (XP comes from squeez savings)', () => {
  for (const a of ACHIEVEMENTS) assert.strictEqual(a.xp, undefined);
});
