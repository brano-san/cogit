import { spawnSync } from 'node:child_process';
import path from 'node:path';

const root = path.resolve(import.meta.dirname, '..');
const cli = path.join(root, 'node_modules/@tauri-apps/cli/tauri.js');

export function withoutSigning(env) {
  return Object.fromEntries(Object.entries(env).filter(([key]) => !/^TAURI_SIGNING_PRIVATE_KEY(?:_PATH|_PASSWORD)?$/i.test(key)));
}

function tauri(args, env) {
  const result = spawnSync(process.execPath, [cli, ...args], { cwd: root, env, stdio: 'inherit' });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 1);
}

export function buildAndBundle(args, env, signing = () => env) {
  const bundle = [];
  for (let i = 0; i < args.length; i++) {
    const arg = args[i];
    if (arg === '--') break;
    if (['--no-bundle', '--help', '-h', '--version', '-V'].includes(arg)) {
      return tauri(['build', ...args], withoutSigning(env));
    }
    if (arg === '--runner' || arg === '-r') {
      i++;
      continue;
    }
    if (arg === '--ignore-version-mismatches' || arg.startsWith('--runner=') || arg.startsWith('-r')) continue;
    bundle.push(arg);
  }
  tauri(['build', '--no-bundle', ...args], withoutSigning(env));
  tauri(['bundle', ...bundle], signing());
}
