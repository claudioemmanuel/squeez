'use strict';
const test = require('node:test');
const assert = require('node:assert');
const crypto = require('node:crypto');
const { expectedSha, verify } = require('./install.js');

const name = 'squeez-linux-x86_64';
const good = Buffer.from('binary');
const sum = crypto.createHash('sha256').update(good).digest('hex');

test('accepts the binary the release lists', () => {
  verify(good, `${sum}  ${name}\n`, name);
  verify(good, `${sum} *${name}\n`, name);
});

test('refuses a tampered binary', () => {
  assert.throws(() => verify(Buffer.from('evil'), `${sum}  ${name}\n`, name), /checksum mismatch/);
});

test('refuses when the release lists no checksum for this exact file', () => {
  assert.throws(() => verify(good, `${sum}  not-${name}\n`, name), /no checksum/);
  assert.strictEqual(expectedSha('', name), null);
});

test('unsupported CPUs get no binary instead of the x64 one', () => {
  const { getBinary } = require('./install.js');
  const real = { platform: process.platform, arch: process.arch };
  const on = (platform, arch) => {
    Object.defineProperty(process, 'platform', { value: platform });
    Object.defineProperty(process, 'arch', { value: arch });
    return getBinary();
  };
  try {
    assert.strictEqual(on('linux', 'arm'), null);
    assert.strictEqual(on('linux', 'arm64'), 'squeez-linux-aarch64');
    assert.strictEqual(on('win32', 'arm64'), 'squeez-windows-x86_64.exe');
  } finally {
    on(real.platform, real.arch);
  }
});
