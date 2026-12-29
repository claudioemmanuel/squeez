#!/usr/bin/env node
'use strict';
/**
 * postinstall — downloads the squeez binary and registers Claude Code hooks.
 * Runs automatically on `npm install -g squeez` or `npx squeez`.
 */
const { execFileSync } = require('child_process');
const crypto = require('crypto');
const https = require('https');
const fs = require('fs');
const path = require('path');
const os = require('os');

const INSTALL_DIR = path.join(os.homedir(), '.claude', 'squeez');
const BINARY = path.join(INSTALL_DIR, 'bin', process.platform === 'win32' ? 'squeez.exe' : 'squeez');
const RELEASES = 'https://github.com/claudioemmanuel/squeez/releases/latest/download';
const INSTALL_SH = 'https://raw.githubusercontent.com/claudioemmanuel/squeez/main/install.sh';

function log(msg) { process.stdout.write(`squeez: ${msg}\n`); }
function warn(msg) { process.stderr.write(`squeez: ${msg}\n`); }

// ── Platform map ───────────────────────────────────────────────────────────
const PLATFORM_MAP = {
  darwin:  { x64: 'squeez-macos-universal', arm64: 'squeez-macos-universal' },
  linux:   { x64: 'squeez-linux-x86_64', arm64: 'squeez-linux-aarch64' },
  // Windows on ARM runs x64 binaries under emulation.
  win32:   { x64: 'squeez-windows-x86_64.exe', arm64: 'squeez-windows-x86_64.exe' },
};

function getBinary() {
  const plat = PLATFORM_MAP[process.platform];
  if (!plat) return null;
  return plat[process.arch] || null;
}

// ── Download helper (Node built-in https, no external deps) ───────────────
function fetchBuffer(url, redirects = 5) {
  return new Promise((resolve, reject) => {
    // https.get throws on any other protocol, so a redirect cannot downgrade.
    https.get(url, (res) => {
      if ([301, 302, 303, 307, 308].includes(res.statusCode) && res.headers.location) {
        res.resume();
        if (redirects === 0) return reject(new Error(`too many redirects for ${url}`));
        try {
          resolve(fetchBuffer(new URL(res.headers.location, url).href, redirects - 1));
        } catch (err) {
          reject(err);
        }
        return;
      }
      if (res.statusCode !== 200) {
        res.resume();
        return reject(new Error(`HTTP ${res.statusCode} for ${url}`));
      }
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => (res.complete ? resolve(Buffer.concat(chunks)) : reject(new Error(`truncated: ${url}`))));
      res.on('error', reject);
    }).on('error', reject);
  });
}

/** Hash listed for `name` in a `sha256sum` file, or null. */
function expectedSha(text, name) {
  for (const line of text.split('\n')) {
    const [hash, file] = line.trim().split(/\s+/);
    if (file && file.replace(/^\*/, '') === name) return hash.toLowerCase();
  }
  return null;
}

/** Throws unless `bytes` match the release checksum for `name`. */
function verify(bytes, checksums, name) {
  const expected = expectedSha(checksums, name);
  if (!expected) throw new Error(`no checksum for ${name} in the release`);
  const actual = crypto.createHash('sha256').update(bytes).digest('hex');
  if (actual !== expected) throw new Error(`checksum mismatch for ${name} — refusing to install`);
}

/** Download the binary and its checksum; write it only when they match. */
async function installBinary(name, dest) {
  const [bytes, sums] = await Promise.all([
    fetchBuffer(`${RELEASES}/${name}`),
    fetchBuffer(`${RELEASES}/checksums.sha256`),
  ]);
  verify(bytes, sums.toString('utf8'), name);
  const tmp = `${dest}.${process.pid}.tmp`;
  fs.writeFileSync(tmp, bytes, { mode: 0o755 });
  fs.renameSync(tmp, dest);
}

async function main() {
  // Same version already installed — just register hooks. An older binary is
  // replaced, or `npm update` would never deliver a fix.
  const present = fs.existsSync(BINARY);
  if (present && installedVersion() === require('./package.json').version) {
    log('binary already up to date — skipping download.');
    registerHooks();
    return;
  }

  // ── Unix: prefer install.sh (also handles hooks + Copilot) ───────────
  if (process.platform !== 'win32') {
    try {
      log('running install.sh …');
      // Fetched whole before it runs: in `curl … | sh` a failed or partial
      // download still ends in a "successful" sh.
      execFileSync('sh', ['-c', `script="$(curl -fsSL ${INSTALL_SH})" && sh -c "$script"`], {
        stdio: 'inherit',
      });
      return;
    } catch (_) {
      warn('install.sh did not complete — trying the Node.js downloader.');
    }
  }

  // ── Fallback: Node.js binary download (no curl required) ─────────────
  const binaryName = getBinary();
  if (!binaryName) {
    warn(`unsupported platform ${process.platform}/${process.arch}.`);
    warn('Download manually from https://github.com/claudioemmanuel/squeez/releases');
    process.exit(present ? 0 : 1);
  }

  fs.mkdirSync(path.join(INSTALL_DIR, 'bin'), { recursive: true });
  fs.mkdirSync(path.join(INSTALL_DIR, 'hooks'), { recursive: true });
  fs.mkdirSync(path.join(INSTALL_DIR, 'sessions'), { recursive: true });

  log(`downloading ${binaryName} …`);
  try {
    await installBinary(binaryName, BINARY);
    log('binary downloaded, checksum verified.');
  } catch (err) {
    warn(`download failed: ${err.message}`);
    warn('Install manually: curl -fsSL https://raw.githubusercontent.com/claudioemmanuel/squeez/main/install.sh | sh');
    // npm hides postinstall output on success: without a failing exit code a
    // refused binary would look like a completed install.
    if (!present) process.exit(1);
    warn('keeping the binary that was already installed.');
  }

  registerHooks();
}

/** `squeez X.Y.Z` → `X.Y.Z`; null when the binary does not run. */
function installedVersion() {
  try {
    return execFileSync(BINARY, ['--version'], { encoding: 'utf8', timeout: 5000 }).trim().split(' ')[1] || null;
  } catch (_) {
    return null;
  }
}

function registerHooks() {
  // Delegate to the binary — the single source of truth for settings.json
  // registration (hooks, buddy, statusline rules). The old inline JS fallback
  // wrote a legacy shape that `squeez setup` has to migrate away.
  try {
    execFileSync(BINARY, ['setup', '--host=claude-code'], { stdio: 'inherit' });
  } catch (err) {
    warn(`squeez setup failed: ${err.message}`);
    warn('run manually: ~/.claude/squeez/bin/squeez setup');
  }
}

if (require.main === module) {
  // Allow skipping (e.g. in CI that only needs the npm package metadata)
  if (process.env.SQUEEZ_SKIP_INSTALL === '1') process.exit(0);
  main().catch(err => { warn(err.message); process.exit(1); });
}

module.exports = { expectedSha, getBinary, verify };
