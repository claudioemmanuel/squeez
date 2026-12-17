'use strict';

// Speech-bubble reactions: classify what just happened in a Bash call and
// pick a canned line for it (lib/reaction-pools.js). Pure functions; the hook
// (lib/reactor.js) owns the state, cooldown and clock.
//
// Every pattern runs against the OUTPUT, never against the command text alone:
// matching "error" loosely is exactly the leak that once paid ~700 XP/day (see
// hooks/post-tool-use.js). The command only narrows commit/push detection.

const { POOLS, MOOD_POOLS } = require('./reaction-pools');
const { normalizeLang } = require('./i18n');

const EVENTS = [
  'merge-conflict',
  'suite-recovered',
  'test-fail',
  'test-pass',
  'type-error',
  'build-fail',
  'lint-fail',
  'commit',
  'push',
  'error',
];

/** Chance that an event actually speaks: frequent, low-signal events talk less. */
const REACT_CHANCE = {
  'merge-conflict': 1,
  'suite-recovered': 1,
  'test-fail': 0.8,
  'build-fail': 0.8,
  push: 0.8,
  'type-error': 0.7,
  commit: 0.7,
  'lint-fail': 0.6,
  error: 0.4,
  'test-pass': 0.35,
};

const MERGE_CONFLICT = /CONFLICT \(|Merge conflict in /;
const TYPE_ERROR = /\berror TS\d{4}\b/;
const BUILD_FAIL = /error\[E\d{4}\]|could not compile|Build failed|Failed to compile|compilation (failed|error)/i;
const LINT_FAIL = /\d+ problems? \(\d+ errors?/;
const COMMIT_CMD = /\bgit\s+commit\b/;
const COMMIT_OUT = /^\[[^\]\s]+ [0-9a-f]{7,}\]/m;
const PUSH_CMD = /\bgit\s+push\b/;
const PUSH_REJECTED = /\[rejected\]|failed to push|fatal:/;
const PUSH_OUT = /->\s+\S+|Everything up-to-date|\[new branch\]/;
// Real failure shapes only: a line that starts with an error label, a trace,
// a panic. A grep hit like "// handle error" or a file named error-page.tsx is
// not an error.
const ERROR_OUT = /^(\w+)?(Error|Exception):\s|^error:|^fatal:|^Traceback \(most recent call last\)|panicked at/m;

/**
 * Event id for a Bash call, or null. `testOutcome` comes from the XP hook
 * ('pass' | 'fail' | null) so both agree on what a test run is;
 * `previousTestRun` turns a pass into 'suite-recovered'.
 */
function classifyBash({ command = '', output = '', testOutcome = null, previousTestRun = null }) {
  if (MERGE_CONFLICT.test(output)) return 'merge-conflict';
  if (testOutcome === 'fail') return 'test-fail';
  if (testOutcome === 'pass') return previousTestRun === 'fail' ? 'suite-recovered' : 'test-pass';
  if (TYPE_ERROR.test(output)) return 'type-error';
  if (BUILD_FAIL.test(output)) return 'build-fail';
  if (LINT_FAIL.test(output)) return 'lint-fail';
  if (PUSH_CMD.test(command)) {
    if (PUSH_REJECTED.test(output)) return 'error';
    if (PUSH_OUT.test(output)) return 'push';
  }
  if (COMMIT_CMD.test(command) && COMMIT_OUT.test(output)) return 'commit';
  if (ERROR_OUT.test(output)) return 'error';
  return null;
}

function pickFrom(list, random) {
  return list[Math.min(list.length - 1, Math.floor(random() * list.length))];
}

/**
 * A line for `event`, or null when the event stays quiet this time (chance
 * roll). Half the time a mood-specific line wins when one exists.
 */
function pickReaction(event, { lang, mood, random = Math.random }) {
  const chance = REACT_CHANCE[event] || 0;
  if (random() >= chance) return null;
  const code = normalizeLang(lang);
  const moodLines = ((MOOD_POOLS[code] || {})[mood] || {})[event];
  if (moodLines && moodLines.length && random() < 0.5) return pickFrom(moodLines, random);
  const lines = (POOLS[code] || POOLS.en)[event];
  return lines && lines.length ? pickFrom(lines, random) : null;
}

module.exports = { EVENTS, REACT_CHANCE, classifyBash, pickReaction };
