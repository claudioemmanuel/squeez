'use strict';

// Canned speech-bubble lines, per language and event (see lib/reactions.js
// EVENTS). Picked locally by the hooks: a reaction costs zero model tokens,
// which is the whole point of a companion that lives inside squeez.
//
// MOOD_POOLS override the base pool for some (mood, event) pairs, so a tired
// or frazzled duck sounds tired or frazzled. Lines stay <= 90 chars (the
// status line bubble wraps them), with no em dash and no emoji.

const POOLS = {
  en: {
    commit: [
      'Committed. Bold of you to call that done.',
      'Another commit. History will judge you.',
      'Saved forever. The blame view never forgets.',
      'Fine. Commit it. I was not consulted.',
    ],
    push: [
      'Pushed. It is the remote\'s problem now.',
      'Off it goes. CI will have opinions.',
      'Pushed. I hope you ran the tests. You did, right?',
    ],
    'merge-conflict': [
      'Merge conflict. Somebody touched your lines.',
      'CONFLICT. Pick a side, I will judge both.',
      'Two truths, one file. Good luck.',
    ],
    'test-fail': [
      'Red. I said nothing. I am saying it now.',
      'The tests disagree with you. I side with the tests.',
      'Failing. Read the first error, not the last.',
      'Red suite. Classic.',
    ],
    'test-pass': [
      'Green. Suspicious, but fine.',
      'Tests pass. Do they test anything, though?',
      'Green. Do not get used to it.',
    ],
    'suite-recovered': [
      'Red to green. I will allow a small quack.',
      'Fixed it. I knew you could. Mostly.',
      'Green again. Write down what broke.',
    ],
    'type-error': [
      'The compiler says no. The compiler is right.',
      'Type error. Not everything is a string, you know.',
      'TypeScript is disappointed. So am I.',
    ],
    'lint-fail': [
      'The linter found things. The linter always finds things.',
      'Lint errors. Tidy up before anyone sees.',
    ],
    'build-fail': [
      'Build failed. It worked on your machine, I assume.',
      'Does not compile. Bold strategy.',
      'Broken build. Start from the first error.',
    ],
    error: [
      'That stack trace has your name on it.',
      'An error. I am shocked. Not really.',
      'Something broke. Read it before you retry it.',
      'Error. Retrying the same thing will not help.',
    ],
  },
  'pt-BR': {
    commit: [
      'Commitou. Corajoso chamar isso de pronto.',
      'Mais um commit. A história vai julgar.',
      'Salvo pra sempre. O blame não esquece.',
      'Tá bom, commita. Ninguém me perguntou nada.',
    ],
    push: [
      'Empurrou. Agora o problema é do remoto.',
      'Foi. O CI vai ter opiniões.',
      'Push feito. Rodou os testes, né? Né?',
    ],
    'merge-conflict': [
      'Conflito de merge. Mexeram nas suas linhas.',
      'CONFLICT. Escolhe um lado, eu julgo os dois.',
      'Duas verdades, um arquivo. Boa sorte.',
    ],
    'test-fail': [
      'Vermelho. Eu não disse nada. Tô dizendo agora.',
      'Os testes discordam de você. Fico com os testes.',
      'Falhou. Lê o primeiro erro, não o último.',
      'Suíte vermelha. Clássico.',
    ],
    'test-pass': [
      'Verde. Suspeito, mas tudo bem.',
      'Passou. Mas testa alguma coisa?',
      'Verde. Não se acostuma.',
    ],
    'suite-recovered': [
      'Do vermelho ao verde. Libero um quack pequeno.',
      'Consertou. Eu sabia. Mais ou menos.',
      'Verde de novo. Anota o que quebrou.',
    ],
    'type-error': [
      'O compilador disse não. O compilador tem razão.',
      'Erro de tipo. Nem tudo é string, sabia?',
      'O TypeScript ficou decepcionado. Eu também.',
    ],
    'lint-fail': [
      'O linter achou coisa. O linter sempre acha.',
      'Erro de lint. Arruma antes que alguém veja.',
    ],
    'build-fail': [
      'Build quebrou. Na sua máquina funcionava, imagino.',
      'Não compila. Estratégia ousada.',
      'Build vermelho. Começa pelo primeiro erro.',
    ],
    error: [
      'Esse stack trace tem o seu nome.',
      'Um erro. Que surpresa. Só que não.',
      'Quebrou. Lê antes de rodar de novo.',
      'Erro. Repetir a mesma coisa não vai ajudar.',
    ],
  },
};

const MOOD_POOLS = {
  en: {
    tired: {
      error: ['Errors at this hour. Go to sleep.', 'I am too tired to be surprised by this error.'],
      'test-fail': ['Red tests and it is late. Tomorrow-you will fix it faster.'],
      commit: ['A late commit. Future you will read this. Be kind.'],
    },
    frazzled: {
      error: ['Another one. Stop, breathe, read the trace.', 'Errors keep coming. Change the approach, not the retry.'],
      'test-fail': ['Still red. Isolate one failing test first.'],
      'build-fail': ['Still broken. One error at a time.'],
      'type-error': ['More type errors. Fix the first, the rest may follow.'],
    },
    happy: {
      'test-pass': ['Green again. I could get used to this. I will not.'],
      commit: ['Good commit. Do not let it go to your head.'],
    },
  },
  'pt-BR': {
    tired: {
      error: ['Erro a essa hora. Vai dormir.', 'Tô cansado demais pra me surpreender com esse erro.'],
      'test-fail': ['Teste vermelho e já é tarde. Amanhã você resolve mais rápido.'],
      commit: ['Commit tarde da noite. O você de amanhã vai ler isso.'],
    },
    frazzled: {
      error: ['Mais um. Para, respira, lê o trace.', 'Os erros não param. Muda a abordagem, não a tentativa.'],
      'test-fail': ['Ainda vermelho. Isola um teste que falha primeiro.'],
      'build-fail': ['Ainda quebrado. Um erro de cada vez.'],
      'type-error': ['Mais erro de tipo. Corrige o primeiro, os outros podem cair junto.'],
    },
    happy: {
      'test-pass': ['Verde de novo. Eu podia me acostumar. Não vou.'],
      commit: ['Commit bom. Não deixa subir pra cabeça.'],
    },
  },
};

module.exports = { POOLS, MOOD_POOLS };
