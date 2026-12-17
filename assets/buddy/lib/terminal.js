'use strict';

// Terminal width for the status line. The host runs the status line command
// with piped stdio, so the script has no tty of its own: the width is read from
// the first ancestor process (the agent CLI) that owns one, with one `ps` and
// one `stty` call. Any failure returns null and the layout falls back to
// placing the companion right after the HUD.

const { execFileSync } = require('node:child_process');

const MAX_DEPTH = 12;

/**
 * Columns from a `ps -A -o pid=,ppid=,tty=` table, walking up from `pid`.
 * `sizeOf(tty)` returns the `stty size` output ("rows cols") or throws.
 */
function columnsFromProcessTable(table, pid, sizeOf) {
  const procs = new Map();
  for (const line of String(table).split('\n')) {
    const [p, pp, tty] = line.trim().split(/\s+/);
    if (p) procs.set(Number(p), { ppid: Number(pp), tty: tty || '' });
  }
  let cur = Number(pid);
  for (let depth = 0; depth < MAX_DEPTH && procs.has(cur); depth++) {
    const { ppid, tty } = procs.get(cur);
    if (tty && !/^\?+$/.test(tty)) {
      try {
        const cols = Number(String(sizeOf(tty)).trim().split(/\s+/)[1]);
        return Number.isFinite(cols) && cols > 0 ? cols : null;
      } catch {
        return null;
      }
    }
    cur = ppid;
  }
  return null;
}

function sttySize(tty) {
  const flag = process.platform === 'darwin' ? '-f' : '-F';
  return execFileSync('stty', [flag, `/dev/${tty}`, 'size'], { encoding: 'utf8', timeout: 500 });
}

/** Terminal columns, or null when they cannot be found. */
function terminalColumns(env = process.env) {
  const fromEnv = Number(env.COLUMNS);
  if (Number.isFinite(fromEnv) && fromEnv > 0) return fromEnv;
  if (process.platform === 'win32') return null;
  try {
    const table = execFileSync('ps', ['-A', '-o', 'pid=,ppid=,tty='], { encoding: 'utf8', timeout: 500 });
    return columnsFromProcessTable(table, process.ppid, sttySize);
  } catch {
    return null;
  }
}

module.exports = { columnsFromProcessTable, terminalColumns };
