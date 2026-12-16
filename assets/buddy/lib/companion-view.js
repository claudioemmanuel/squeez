'use strict';

// Layout of the companion the way the original /buddy drew it: a speech bubble
// on the left whose tail points at the sprite, the sprite on the right, the
// name centered under it, the whole block pinned to the right edge of the
// terminal. The HUD meters keep the left side.
//
// ASCII-only box (`.-'|`): box-drawing glyphs are East Asian Ambiguous and take
// two columns in some terminals, which would break the right alignment (same
// glyph rule as lib/art.js).

const ANSI = /\x1b\[[0-9;]*m/g;
const KEEP_INDENT = '\u2800';

/** Columns a string occupies, ignoring ANSI color codes. */
function visibleWidth(text) {
  return [...String(text).replace(ANSI, '')].length;
}

function padVisible(text, width) {
  return text + ' '.repeat(Math.max(0, width - visibleWidth(text)));
}

/** Word wrap to `width` columns, at most `maxLines` lines (the last one ellipsized). */
function wrapText(text, width, maxLines = 3) {
  const lines = [];
  let current = '';
  for (const word of String(text).split(/\s+/).filter(Boolean)) {
    const chunk = [...word].length > width ? [...word].slice(0, width).join('') : word;
    if (!current) current = chunk;
    else if (visibleWidth(current) + 1 + visibleWidth(chunk) <= width) current += ` ${chunk}`;
    else {
      lines.push(current);
      current = chunk;
    }
  }
  if (current) lines.push(current);
  if (lines.length <= maxLines) return lines;
  const kept = lines.slice(0, maxLines);
  const last = [...`${kept[maxLines - 1]} ${lines[maxLines]}`].slice(0, width - 1).join('');
  kept[maxLines - 1] = `${last}…`;
  return kept;
}

/** Bubble box for `text`, `inner` columns of text per line. */
function renderBubble(text, inner) {
  const body = wrapText(text, inner).map((line) => `| ${padVisible(line, inner)} |`);
  const edge = '-'.repeat(inner + 2);
  return [`.${edge}.`, ...body, `'${edge}'`];
}

/**
 * Rows of the companion block: `{ bubble, body }`, both fixed width per
 * column. The bubble is vertically centered on the face row (the `<(` line),
 * where a `-` tail joins it to the sprite.
 */
function composeCompanion({ sprite, label, bubble }) {
  const spriteWidth = Math.max(...sprite.map(visibleWidth), visibleWidth(label));
  const labelPad = Math.floor((spriteWidth - visibleWidth(label)) / 2);
  const body = [...sprite, ' '.repeat(labelPad) + label].map((line) => padVisible(line, spriteWidth));

  if (!bubble || !bubble.length) return body.map((line) => ({ bubble: '', body: line }));

  const face = Math.max(0, sprite.findIndex((line) => line.includes('<(')));
  const start = Math.max(0, face - Math.floor(bubble.length / 2));
  const height = Math.max(body.length, start + bubble.length);
  const bubbleWidth = visibleWidth(bubble[0]);
  const rows = [];
  for (let i = 0; i < height; i++) {
    const part = bubble[i - start];
    const tail = i === face && part ? '-' : ' ';
    rows.push({
      bubble: `${part ? part : ' '.repeat(bubbleWidth)}${tail} `,
      body: body[i] || ' '.repeat(visibleWidth(body[0])),
    });
  }
  return rows;
}

/**
 * Joins the HUD (left) and the companion (right) line by line. With a known
 * `columns`, the companion ends `margin` columns before the edge; unknown or
 * too narrow, it follows the HUD after `gap` spaces.
 */
function layoutStatus(left, right, { columns, margin = 2, gap = 3 }) {
  const leftWidth = Math.max(0, ...left.map(visibleWidth));
  const rightWidth = Math.max(0, ...right.map(visibleWidth));
  const aligned = Number.isFinite(columns) ? columns - margin - rightWidth : 0;
  const start = Math.max(leftWidth + gap, aligned);
  const height = Math.max(left.length, right.length);
  const lines = [];
  for (let i = 0; i < height; i++) {
    const l = left[i] || '';
    const r = right[i] || '';
    // The host trims leading whitespace, which would pull a row with no HUD
    // text (the duck's feet, its name) back to column 0. A braille blank
    // (U+2800) is one column wide, invisible and not whitespace.
    const lead = l || (r ? KEEP_INDENT : '');
    lines.push(r ? padVisible(lead, start) + r : l);
  }
  return lines;
}

module.exports = { KEEP_INDENT, visibleWidth, wrapText, renderBubble, composeCompanion, layoutStatus };
