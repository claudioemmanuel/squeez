'use strict';

// Session mood: a pure read of the recent reaction events plus the clock.
// Nothing here is persisted beyond the event list itself (state.recentEvents),
// so the mood can never drift out of sync with what actually happened.

const MOODS = ['frazzled', 'proud', 'happy', 'tired', 'focused'];
const MAX_EVENTS = 20;
const WINDOW_MS = 10 * 60 * 1000;
const LONG_SESSION_MS = 3 * 60 * 60 * 1000;
const FRAZZLED_FAILURES = 3;

const FAILURES = new Set(['error', 'test-fail', 'build-fail', 'type-error', 'lint-fail', 'merge-conflict']);
const WINS = new Set(['test-pass', 'commit', 'push']);
const TRIUMPHS = new Set(['suite-recovered', 'achievement']);

/**
 * Mood id, in priority order: frazzled > proud > happy > tired > focused.
 * `hour` is the local hour (0-23), passed in so tests never depend on the
 * machine time zone.
 */
function resolveMood({ events = [], nowMs, hour, sessionStartedAt }) {
  const recent = events.filter((e) => nowMs - e.at <= WINDOW_MS);
  const failures = recent.filter((e) => FAILURES.has(e.type)).length;
  if (failures >= FRAZZLED_FAILURES) return 'frazzled';

  const last = recent[recent.length - 1];
  if (last && TRIUMPHS.has(last.type)) return 'proud';
  if (failures === 0 && recent.some((e) => WINS.has(e.type))) return 'happy';

  const lateNight = hour >= 23 || hour < 6;
  const longSession = Number.isFinite(sessionStartedAt) && nowMs - sessionStartedAt > LONG_SESSION_MS;
  if (lateNight || longSession) return 'tired';
  return 'focused';
}

/** New event list with `type` appended, trimmed to the newest MAX_EVENTS. */
function recordEvent(events, type, at) {
  return [...(Array.isArray(events) ? events : []), { type, at }].slice(-MAX_EVENTS);
}

const MOOD_LABELS = {
  en: { frazzled: 'frazzled', proud: 'proud', happy: 'happy', tired: 'tired', focused: 'focused' },
  'pt-BR': { frazzled: 'pilhado', proud: 'orgulhoso', happy: 'contente', tired: 'cansado', focused: 'focado' },
};

function moodLabel(mood, lang) {
  return (MOOD_LABELS[lang] || MOOD_LABELS.en)[mood] || mood;
}

/** Mood for a buddy state right now (local clock). */
function currentMood(state, now = new Date()) {
  return resolveMood({
    events: state.recentEvents,
    nowMs: now.getTime(),
    hour: now.getHours(),
    sessionStartedAt: Number(state.sessionStartedAt),
  });
}

module.exports = { MOODS, MAX_EVENTS, resolveMood, recordEvent, moodLabel, currentMood };
