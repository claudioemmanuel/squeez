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
