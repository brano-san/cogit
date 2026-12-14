import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';

const keyPath = path.join(process.env.USERPROFILE || os.homedir(), '.cogit', 'cogit-updater.key');
if (!fs.existsSync(keyPath)) {
  console.error(`Updater key not found at: ${keyPath}`);
  process.exit(1);
}

const root = path.resolve(import.meta.dirname, '..');
const cli = path.join(root, 'node_modules/@tauri-apps/cli/tauri.js');
const env = { ...process.env, CI: '1' };
delete env.TAURI_SIGNING_PRIVATE_KEY;
delete env.TAURI_SIGNING_PRIVATE_KEY_PATH;
delete env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD;

function tauri(args, environment) {
  const result = spawnSync(process.execPath, [cli, ...args], { cwd: root, env: environment, stdio: 'inherit' });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 1);
}

tauri(['build', '--ci', '--no-bundle'], env);
tauri(['bundle', '--ci'], {
  ...env,
  TAURI_SIGNING_PRIVATE_KEY: fs.readFileSync(keyPath, 'utf8').trim(),
  TAURI_SIGNING_PRIVATE_KEY_PASSWORD: '',
});
