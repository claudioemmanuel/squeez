'use strict';

const test = require('node:test');
const assert = require('node:assert');
const { resolveMood, recordEvent, MOODS, MAX_EVENTS } = require('../lib/mood');

const MIN = 60 * 1000;
const NOW = 1_800_000_000_000;
const ev = (type, minutesAgo) => ({ type, at: NOW - minutesAgo * MIN });

test('three recent failures make the duck frazzled, even at night', () => {
  const events = [ev('error', 1), ev('test-fail', 2), ev('type-error', 3)];
  assert.strictEqual(resolveMood({ events, nowMs: NOW, hour: 2, sessionStartedAt: NOW }), 'frazzled');
});

test('old failures fall out of the window', () => {
  const events = [ev('error', 30), ev('test-fail', 31), ev('type-error', 32)];
  assert.strictEqual(resolveMood({ events, nowMs: NOW, hour: 14, sessionStartedAt: NOW }), 'focused');
});

test('a suite that went red to green makes it proud', () => {
  const events = [ev('test-fail', 4), ev('suite-recovered', 1)];
  assert.strictEqual(resolveMood({ events, nowMs: NOW, hour: 14, sessionStartedAt: NOW }), 'proud');
});

test('recent wins with no failures make it happy', () => {
  assert.strictEqual(resolveMood({ events: [ev('commit', 2)], nowMs: NOW, hour: 14, sessionStartedAt: NOW }), 'happy');
  assert.strictEqual(
    resolveMood({ events: [ev('error', 3), ev('commit', 2)], nowMs: NOW, hour: 14, sessionStartedAt: NOW }),
    'focused'
  );
});

test('late night or a session over 3 hours makes it tired', () => {
  assert.strictEqual(resolveMood({ events: [], nowMs: NOW, hour: 23, sessionStartedAt: NOW }), 'tired');
  assert.strictEqual(resolveMood({ events: [], nowMs: NOW, hour: 4, sessionStartedAt: NOW }), 'tired');
  assert.strictEqual(resolveMood({ events: [], nowMs: NOW, hour: 15, sessionStartedAt: NOW - 181 * MIN }), 'tired');
  assert.strictEqual(resolveMood({ events: [], nowMs: NOW, hour: 15, sessionStartedAt: NOW - 60 * MIN }), 'focused');
});

test('recordEvent keeps only the newest MAX_EVENTS entries', () => {
  let events = [];
  for (let i = 0; i < MAX_EVENTS + 5; i++) events = recordEvent(events, 'commit', i);
  assert.strictEqual(events.length, MAX_EVENTS);
  assert.strictEqual(events[events.length - 1].at, MAX_EVENTS + 4);
});

test('MOODS lists every mood resolveMood can return', () => {
  assert.deepStrictEqual([...MOODS].sort(), ['focused', 'frazzled', 'happy', 'proud', 'tired']);
});
