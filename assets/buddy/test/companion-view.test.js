'use strict';

const test = require('node:test');
const assert = require('node:assert');
const {
  wrapText,
  renderBubble,
  composeCompanion,
  layoutStatus,
  visibleWidth,
  KEEP_INDENT,
} = require('../lib/companion-view');
const { columnsFromProcessTable } = require('../lib/terminal');

const SPRITE = ['    ___', '  <(-ಠ)__', '   ( ._> /', ' ~~~`---\'~~~'];

test('wrapText breaks on words and ellipsizes past maxLines', () => {
  assert.deepStrictEqual(wrapText('one two three four', 9), ['one two', 'three', 'four']);
  assert.deepStrictEqual(wrapText('aaa bbb ccc ddd eee fff', 7, 2), ['aaa bbb', 'ccc dd…']);
});

test('renderBubble draws an ASCII box of even width', () => {
  const lines = renderBubble('Pushed. CI will have opinions.', 14);
  assert.deepStrictEqual(lines, [
    '.----------------.',
    '| Pushed. CI     |',
    '| will have      |',
    '| opinions.      |',
    "'----------------'",
  ]);
});

test('composeCompanion centers the name under the sprite and points the tail at the face', () => {
  const rows = composeCompanion({ sprite: SPRITE, label: 'Pato', bubble: renderBubble('Red.', 6) });
  const face = rows.findIndex((r) => r.body.includes('<('));
  assert.strictEqual(rows[face].bubble.endsWith('- '), true, 'tail on the face row');
  const last = rows[rows.length - 1].body;
  assert.strictEqual(last.trim(), 'Pato');
  assert.strictEqual(visibleWidth(last), visibleWidth(rows[0].body));
  const widths = new Set(rows.map((r) => visibleWidth(r.bubble)));
  assert.strictEqual(widths.size, 1, 'bubble column has one width');
});

test('composeCompanion without a bubble has an empty bubble column', () => {
  const rows = composeCompanion({ sprite: SPRITE, label: 'Pato', bubble: null });
  assert.ok(rows.every((r) => r.bubble === ''));
  assert.strictEqual(rows.length, SPRITE.length + 1);
});

/** Visible column where `part` starts in `line`. */
const columnOf = (line, part) => visibleWidth(line.slice(0, line.indexOf(part)));

test('layoutStatus right-aligns the companion block to the terminal width', () => {
  const left = ['\x1b[2mproj\x1b[0m', '5h 10%'];
  const right = ['  <(-ಠ)__', '    Pato'];
  const lines = layoutStatus(left, right, { columns: 40, margin: 2 });
  // Widest right row is 9 columns: the block starts at 40 - 2 - 9.
  assert.strictEqual(columnOf(lines[0], right[0]), 29);
  assert.strictEqual(columnOf(lines[1], right[1]), 29);
  assert.ok(lines[0].startsWith('\x1b[2mproj'));
});

test('REGRESSION: a row with no HUD text keeps its indent after the host trims it', () => {
  // Seen in Claude Code: the duck's feet and name rows jumped to column 0.
  const right = ['top', 'feet', 'Pato'];
  const lines = layoutStatus(['abc'], right, { columns: 30, margin: 2 });
  for (let i = 1; i < lines.length; i++) {
    assert.ok(lines[i].startsWith(KEEP_INDENT), JSON.stringify(lines[i]));
    assert.strictEqual(lines[i].trimStart(), lines[i]);
    assert.strictEqual(columnOf(lines[i], right[i]), columnOf(lines[0], right[0]));
  }
});

test('layoutStatus with unknown width places the companion right after the HUD', () => {
  const lines = layoutStatus(['abc'], ['XY'], { columns: null, margin: 2, gap: 3 });
  assert.strictEqual(lines[0], 'abc   XY');
});

test('columnsFromProcessTable walks up to the first ancestor with a tty', () => {
  const table = ' 300   200 ??\n 200   100 ttys004\n 100     1 ttys004\n';
  const seen = [];
  const cols = columnsFromProcessTable(table, 300, (tty) => {
    seen.push(tty);
    return '45 154';
  });
  assert.strictEqual(cols, 154);
  assert.deepStrictEqual(seen, ['ttys004']);
  assert.strictEqual(columnsFromProcessTable(table, 999, () => '45 154'), null);
});
