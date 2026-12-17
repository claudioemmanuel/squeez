'use strict';

const test = require('node:test');
const assert = require('node:assert');
const { classifyBash, pickReaction, REACT_CHANCE, EVENTS } = require('../lib/reactions');
const { POOLS, MOOD_POOLS } = require('../lib/reaction-pools');

test('classifyBash: merge conflict wins over everything else', () => {
  const out = 'Auto-merging a.ts\nCONFLICT (content): Merge conflict in a.ts\nerror: could not apply';
  assert.strictEqual(classifyBash({ command: 'git rebase main', output: out, testOutcome: null }), 'merge-conflict');
});

test('classifyBash: test outcome maps to test events, red to green is suite-recovered', () => {
  assert.strictEqual(classifyBash({ command: 'npm test', output: '', testOutcome: 'fail' }), 'test-fail');
  assert.strictEqual(classifyBash({ command: 'npm test', output: '', testOutcome: 'pass' }), 'test-pass');
  assert.strictEqual(
    classifyBash({ command: 'npm test', output: '', testOutcome: 'pass', previousTestRun: 'fail' }),
    'suite-recovered'
  );
});

test('classifyBash: compiler, type checker and linter failures', () => {
  assert.strictEqual(
    classifyBash({ command: 'npx tsc', output: "src/a.ts(3,1): error TS2322: Type 'x'", testOutcome: null }),
    'type-error'
  );
  assert.strictEqual(
    classifyBash({ command: 'cargo build', output: 'error[E0308]: mismatched types\ncould not compile', testOutcome: null }),
    'build-fail'
  );
  assert.strictEqual(
    classifyBash({ command: 'npx eslint .', output: '✖ 3 problems (2 errors, 1 warning)', testOutcome: null }),
    'lint-fail'
  );
});

test('classifyBash: commit and push need both the command and a matching output', () => {
  assert.strictEqual(
    classifyBash({ command: 'git commit -m x', output: '[main 1a2b3c4] x\n 1 file changed', testOutcome: null }),
    'commit'
  );
  assert.strictEqual(
    classifyBash({ command: 'echo "[main 1a2b3c4]"', output: '[main 1a2b3c4]', testOutcome: null }),
    null
  );
  assert.strictEqual(
    classifyBash({ command: 'git push', output: 'To github.com:a/b.git\n   1a2b3c4..5d6e7f8  main -> main', testOutcome: null }),
    'push'
  );
  assert.strictEqual(
    classifyBash({ command: 'git push', output: ' ! [rejected]        main -> main (fetch first)', testOutcome: null }),
    'error'
  );
});

test('REGRESSION: the word "error" in a command or a plain grep hit is not an error event', () => {
  // The XP leak in hooks/post-tool-use.js came from matching "error" loosely;
  // reactions must not repeat it.
  assert.strictEqual(classifyBash({ command: 'grep -rn error src', output: 'src/a.js: // handle error', testOutcome: null }), null);
  assert.strictEqual(classifyBash({ command: 'ls', output: 'error-page.tsx', testOutcome: null }), null);
  assert.strictEqual(classifyBash({ command: 'node x.js', output: 'Error: boom\n    at main (x.js:1:1)', testOutcome: null }), 'error');
});

test('pickReaction: respects the per-event chance with an injected random', () => {
  const never = pickReaction('test-pass', { lang: 'en', mood: 'focused', random: () => 0.99 });
  assert.strictEqual(never, null);
  const always = pickReaction('merge-conflict', { lang: 'en', mood: 'focused', random: () => 0.99 });
  assert.ok(POOLS.en['merge-conflict'].includes(always));
});

test('pickReaction: mood pool is used when it exists and the coin says so', () => {
  const line = pickReaction('error', { lang: 'pt-BR', mood: 'tired', random: () => 0 });
  assert.ok(MOOD_POOLS['pt-BR'].tired.error.includes(line));
});

test('every event has a chance and a non-empty pool in both languages', () => {
  for (const event of EVENTS) {
    assert.ok(REACT_CHANCE[event] > 0, `chance for ${event}`);
    for (const lang of ['en', 'pt-BR']) {
      assert.ok(POOLS[lang][event] && POOLS[lang][event].length > 0, `${lang} pool for ${event}`);
    }
  }
});

test('pool lines fit the bubble and avoid em dashes and emoji', () => {
  const all = [POOLS, MOOD_POOLS].flatMap((table) =>
    Object.values(table).flatMap((byKey) =>
      Object.values(byKey).flatMap((v) => (Array.isArray(v) ? v : Object.values(v).flat()))
    )
  );
  for (const line of all) {
    assert.ok(line.length <= 90, `too long: ${line}`);
    assert.ok(!line.includes('—'), `em dash: ${line}`);
    assert.ok(!/\p{Extended_Pictographic}/u.test(line), `emoji: ${line}`);
  }
});
