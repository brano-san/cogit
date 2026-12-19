import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { markPortable, PREFIX } from './mark-portable.mjs';

const binary = (...flags) =>
  Buffer.concat(flags.flatMap((flag) => [Buffer.from('\0code\0'), PREFIX, Buffer.from(flag)]));

test('sets the flag byte after the marker and nothing else', () => {
  const bytes = binary('0');
  const before = Buffer.from(bytes);
  const offset = markPortable(bytes);
  assert.equal(bytes[offset], 0x31);
  bytes[offset] = 0x30;
  assert.deepEqual(bytes, before);
});

test('refuses a binary without the marker, with it twice, or already portable', () => {
  assert.throws(() => markPortable(Buffer.from('no marker here')), /not in this binary/);
  assert.throws(() => markPortable(binary('0', '0')), /more than once/);
  assert.throws(() => markPortable(binary('1')), /already portable/);
  assert.throws(() => markPortable(binary('x')), /unexpected flag byte/);
});

test('the Rust side declares the same marker', () => {
  const rust = fs.readFileSync(path.join(import.meta.dirname, '../../src-tauri/src/portable_mode.rs'), 'utf8');
  assert.ok(rust.includes(`b"${PREFIX.toString()}"`));
  assert.ok(rust.includes(`*b"${PREFIX.toString()}0"`));
});
