import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { buildAndBundle, withoutSigning } from './tauri-release.mjs';

const keyPath = path.join(process.env.USERPROFILE || os.homedir(), '.cogit', 'cogit-updater.key');
if (!fs.existsSync(keyPath)) {
  console.error(`Updater key not found at: ${keyPath}`);
  process.exit(1);
}

const env = { ...withoutSigning(process.env), CI: '1' };
buildAndBundle(['--ci'], env, () => ({
  ...env,
  TAURI_SIGNING_PRIVATE_KEY: fs.readFileSync(keyPath, 'utf8').trim(),
  TAURI_SIGNING_PRIVATE_KEY_PASSWORD: '',
}));
