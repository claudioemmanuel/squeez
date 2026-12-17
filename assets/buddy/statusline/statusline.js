#!/usr/bin/env node
'use strict';

// Full squeez status line: meters on the left (project/model, 5h window, 7d
// window, context pressure) and the companion on the right, where the original
// /buddy sat: reaction bubble, sprite, rank and XP. Replaces the third-party
// HUD — nothing is chained.

const fs = require('fs');

const { readState, currentRank } = require('../lib/state');
const { fillBody, renderStatusline, ansiFg, hexToRgb, ANSI_RESET } = require('../lib/art');
const { stageFromRank } = require('../lib/engine');
const { buildHudLines } = require('../lib/hud');
const { getUsage } = require('../lib/usage');
const { currentLang } = require('../lib/i18n');
const { renderBubble, composeCompanion, layoutStatus, visibleWidth } = require('../lib/companion-view');
const { terminalColumns } = require('../lib/terminal');

const SHINY_CYAN = '#22D3EE';
const DIM = '\x1b[2m';
// The host draws the status line with its own padding, so its usable width is
// a few columns short of the terminal's; past it, lines end in "…".
const MARGIN = 8;
const GAP = 3;
/** How long a reaction stays on screen. */
const BUBBLE_TTL_MS = 60 * 1000;
/** Bubble text widths to try, widest first; none fits -> no bubble. */
const BUBBLE_WIDTHS = [28, 18];

function readStdin() {
  try {
    return JSON.parse(fs.readFileSync(0, 'utf8'));
  } catch {
    return {};
  }
}

/** Reaction text while it is fresh, else null. */
function activeComment(state, nowMs) {
  const at = Number(state.lastCommentAt);
  if (!state.lastComment || !Number.isFinite(at) || nowMs - at > BUBBLE_TTL_MS) return null;
  return state.lastComment;
}

/**
 * Companion block (bubble + sprite + name) as right-hand lines. Tries the
 * bubble widths in order and drops the bubble when even the narrow one would
 * collide with the HUD.
 */
function companionLines({ state, rank, lang, hudWidth, columns, nowMs, ansi }) {
  const duckHex = state.shiny ? SHINY_CYAN : rank.hex;
  const sprite = fillBody(state.archetype, stageFromRank(rank.index));
  const label = `${rank.label} · XP ${state.xp}`;
  const comment = activeComment(state, nowMs);

  const fits = (rows) =>
    !Number.isFinite(columns) ||
    hudWidth + GAP + visibleWidth(rows[0].bubble + rows[0].body) <= columns - MARGIN;
  let rows = composeCompanion({ sprite, label, bubble: null });
  for (const width of comment ? BUBBLE_WIDTHS : []) {
    const candidate = composeCompanion({ sprite, label, bubble: renderBubble(comment, width) });
    if (fits(candidate)) {
      rows = candidate;
      break;
    }
  }

  const paint = (text, i) => {
    if (!ansi) return text;
    if (i === sprite.length) {
      // rank row: the rank in its rarity color, the XP dimmed
      const cut = text.indexOf(' · XP');
      return ansiFg(hexToRgb(rank.hex)) + text.slice(0, cut) + ANSI_RESET + DIM + text.slice(cut) + ANSI_RESET;
    }
    return ansiFg(hexToRgb(duckHex)) + text + ANSI_RESET;
  };
  return rows.map((row, i) => row.bubble + paint(row.body, i));
}

function render(input, usage, { ansi = !process.env.NO_COLOR, columns = terminalColumns(), nowMs = Date.now() } = {}) {
  const state = readState();
  const lang = currentLang();
  const rank = currentRank(state, lang);

  const hud = buildHudLines({ input, usage, ansi, lang });
  const hudWidth = Math.max(0, ...hud.map(visibleWidth));
  const right = companionLines({ state, rank, lang, hudWidth, columns, nowMs, ansi });
  return layoutStatus(hud, right, { columns, margin: MARGIN, gap: GAP }).map((l) => l.trimEnd()).join('\n');
}

function main() {
  // --compact: a single line (`<(ಠ)__ C`), for anyone who wants to chain it into another HUD.
  if (process.argv.includes('--compact')) {
    const state = readState();
    const rank = currentRank(state);
    process.stdout.write(
      `${renderStatusline({
        archetype: state.archetype,
        rankLabel: rank.label,
        rankHex: rank.hex,
        shiny: state.shiny,
        ansi: true,
      })}\n`
    );
    return;
  }

  const input = readStdin();
  getUsage((usage) => {
    process.stdout.write(`${render(input, usage)}\n`);
  });
}

if (require.main === module) main();

module.exports = { render };
