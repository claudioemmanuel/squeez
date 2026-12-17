'use strict';

// Applies one hook event to the buddy state: mood history, lifetime counters,
// achievement unlocks and the speech bubble. Clock, language and randomness
// are injected so every branch is table-testable.

const { pickReaction } = require('./reactions');
const { recordEvent, currentMood } = require('./mood');
const { EMPTY_COUNTERS, countEvent, newlyUnlocked, achievementName } = require('./achievements');
const { messages } = require('./i18n');

/** Minimum gap between two ordinary reactions, so the bubble is not a ticker. */
const COOLDOWN_MS = 45 * 1000;
/** Events important enough to speak through the cooldown. */
const URGENT = new Set(['merge-conflict', 'suite-recovered']);
const NIGHT_OWL_END_HOUR = 5;

function isoDate(now) {
  return now.toISOString().slice(0, 10);
}

function say(state, line, now) {
  state.lastComment = line;
  state.lastCommentAt = now.getTime();
}

/**
 * Mutates `state` for one hook call. `event` is a lib/reactions.js event id
 * or null (a call that only counts as activity). Returns the ids unlocked now.
 */
function react(state, { event, now, lang, random = Math.random }) {
  state.counters = { ...EMPTY_COUNTERS, ...(state.counters || {}) };
  state.achievements = state.achievements || {};

  if (now.getHours() < NIGHT_OWL_END_HOUR) state.counters.lateNight += 1;
  if (event) {
    countEvent(state.counters, event);
    state.recentEvents = recordEvent(state.recentEvents, event, now.getTime());
  }

  const savedTokens = Number(state.squeez && state.squeez.lifetimeNetSaved) || 0;
  const unlocked = newlyUnlocked({ counters: state.counters, savedTokens, unlocked: state.achievements });
  if (unlocked.length) {
    for (const id of unlocked) state.achievements[id] = isoDate(now);
    state.recentEvents = recordEvent(state.recentEvents, 'achievement', now.getTime());
    say(state, messages(lang).unlocked({ name: achievementName(unlocked[0], lang), more: unlocked.length - 1 }), now);
    return unlocked;
  }

  if (!event) return unlocked;
  const since = now.getTime() - (Number(state.lastCommentAt) || 0);
  if (since < COOLDOWN_MS && !URGENT.has(event)) return unlocked;

  const line = pickReaction(event, { lang, mood: currentMood(state, now), random });
  if (line) say(state, line, now);
  return unlocked;
}

module.exports = { COOLDOWN_MS, react };
