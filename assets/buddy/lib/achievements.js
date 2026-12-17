'use strict';

// Achievements: lifetime counters plus thresholds. They are a collection, not
// an XP source: XP comes from squeez savings (lib/squeez.js) and a capped
// trickle of actions, and an achievement that paid XP would reopen the grind
// that the action cap closed.

const EMPTY_COUNTERS = {
  sessions: 0,
  daysActive: 0,
  commits: 0,
  testsFailed: 0,
  suitesRecovered: 0,
  mergeConflicts: 0,
  lateNight: 0,
  pets: 0,
};

/** Reaction event -> counter it increments. */
const EVENT_COUNTERS = {
  commit: 'commits',
  'test-fail': 'testsFailed',
  'suite-recovered': 'suitesRecovered',
  'merge-conflict': 'mergeConflicts',
};

// `counter: 'savedTokens'` reads squeez lifetime net savings instead of a counter.
const ACHIEVEMENTS = [
  { id: 'first-commit', counter: 'commits', threshold: 1 },
  { id: 'commits-100', counter: 'commits', threshold: 100 },
  { id: 'red-to-green', counter: 'suitesRecovered', threshold: 1 },
  { id: 'red-to-green-25', counter: 'suitesRecovered', threshold: 25 },
  { id: 'red-50', counter: 'testsFailed', threshold: 50 },
  { id: 'merge-conflict', counter: 'mergeConflicts', threshold: 1 },
  { id: 'night-owl', counter: 'lateNight', threshold: 1 },
  { id: 'pets-10', counter: 'pets', threshold: 10 },
  { id: 'sessions-100', counter: 'sessions', threshold: 100 },
  { id: 'days-30', counter: 'daysActive', threshold: 30 },
  { id: 'saver-1m', counter: 'savedTokens', threshold: 1_000_000 },
  { id: 'saver-10m', counter: 'savedTokens', threshold: 10_000_000 },
];

const NAMES = {
  en: {
    'first-commit': ['First commit', 'Make a commit with the duck watching'],
    'commits-100': ['Serial committer', '100 commits'],
    'red-to-green': ['Red to green', 'Turn a failing suite green'],
    'red-to-green-25': ['Firefighter', 'Turn a failing suite green 25 times'],
    'red-50': ['Thick skin', 'See 50 failing test runs'],
    'merge-conflict': ['Conflict survivor', 'Hit a merge conflict'],
    'night-owl': ['Night owl', 'Work between midnight and 5am'],
    'pets-10': ['Spoiled', 'Pet the duck 10 times'],
    'sessions-100': ['Regular', '100 sessions'],
    'days-30': ['Habit', 'Active on 30 different days'],
    'saver-1m': ['Penny pincher', 'squeez saved 1M net tokens'],
    'saver-10m': ['Token miser', 'squeez saved 10M net tokens'],
  },
  'pt-BR': {
    'first-commit': ['Primeiro commit', 'Fazer um commit com o pato olhando'],
    'commits-100': ['Commitador serial', '100 commits'],
    'red-to-green': ['Do vermelho ao verde', 'Fazer uma suíte vermelha passar'],
    'red-to-green-25': ['Bombeiro', 'Fazer uma suíte vermelha passar 25 vezes'],
    'red-50': ['Casca grossa', 'Ver 50 rodadas de teste falhando'],
    'merge-conflict': ['Sobrevivente de conflito', 'Pegar um conflito de merge'],
    'night-owl': ['Coruja', 'Trabalhar entre meia-noite e 5h'],
    'pets-10': ['Mimado', 'Fazer carinho no pato 10 vezes'],
    'sessions-100': ['Frequentador', '100 sessões'],
    'days-30': ['Hábito', 'Ativo em 30 dias diferentes'],
    'saver-1m': ['Mão de vaca', 'squeez economizou 1M de tokens líquidos'],
    'saver-10m': ['Pão-duro', 'squeez economizou 10M de tokens líquidos'],
  },
};

function entry(id, lang) {
  return (NAMES[lang] || NAMES.en)[id] || NAMES.en[id] || [id, ''];
}

const achievementName = (id, lang) => entry(id, lang)[0];
const achievementDescription = (id, lang) => entry(id, lang)[1];

/** Increments the counter `event` maps to (mutates `counters`). */
function countEvent(counters, event) {
  const key = EVENT_COUNTERS[event];
  if (key) counters[key] = (Number(counters[key]) || 0) + 1;
  return counters;
}

/** Ids that the current counters reach and `unlocked` does not hold yet, in list order. */
function newlyUnlocked({ counters, savedTokens, unlocked }) {
  return ACHIEVEMENTS.filter((a) => {
    if (unlocked && unlocked[a.id]) return false;
    const value = a.counter === 'savedTokens' ? savedTokens : Number(counters[a.counter]) || 0;
    return value >= a.threshold;
  }).map((a) => a.id);
}

module.exports = {
  ACHIEVEMENTS,
  EMPTY_COUNTERS,
  countEvent,
  newlyUnlocked,
  achievementName,
  achievementDescription,
};
