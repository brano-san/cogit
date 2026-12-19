// Turns a built Cogit binary into the portable one by flipping the flag byte after the marker
// that src-tauri/src/portable_mode.rs puts in it: the release builds the program once and
// patches the copy that becomes the portable zip or AppImage, before it is signed.
// Usage: node scripts/ci/mark-portable.mjs <binary>
import fs from 'node:fs';
import { pathToFileURL } from 'node:url';

export const PREFIX = Buffer.from('COGIT-PORTABLE-BUILD-FLAG:');

/** Sets the flag in `bytes` in place; throws unless the marker occurs once, unset. */
export function markPortable(bytes) {
  const at = bytes.indexOf(PREFIX);
  if (at < 0) throw new Error('the portable marker is not in this binary');
  if (bytes.indexOf(PREFIX, at + 1) >= 0) throw new Error('the portable marker occurs more than once');
  const flag = at + PREFIX.length;
  if (bytes[flag] === 0x31) throw new Error('this binary is already portable');
  if (bytes[flag] !== 0x30) throw new Error(`unexpected flag byte 0x${bytes[flag]?.toString(16)} after the marker`);
  bytes[flag] = 0x31;
  return flag;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const file = process.argv[2];
  if (!file) {
    console.error('Usage: node scripts/ci/mark-portable.mjs <binary>');
    process.exit(2);
  }
  try {
    const bytes = fs.readFileSync(file);
    const offset = markPortable(bytes);
    fs.writeFileSync(file, bytes);
    if (fs.readFileSync(file)[offset] !== 0x31) throw new Error('the flag did not stick');
    console.log(`${file}: portable flag set at offset ${offset}`);
  } catch (err) {
    console.error(`::error::${file}: ${err.message}`);
    process.exit(1);
  }
}
