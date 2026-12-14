import assert from 'node:assert/strict';
import childProcess from 'node:child_process';
import fs from 'node:fs';
import { syncBuiltinESMExports } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';

function fixture(t) {
  const root = process.env.CARGO_TARGET_DIR ? path.join(process.env.CARGO_TARGET_DIR, 'fixtures') : os.tmpdir();
  fs.mkdirSync(root, { recursive: true });
  const dir = fs.mkdtempSync(path.join(root, 'cogit-tools-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  return dir;
}

test('the OOM generator refuses an existing nonempty folder before starting Git', (t) => {
  const dir = fixture(t);
  const marker = path.join(dir, 'keep');
  fs.writeFileSync(marker, 'original');
  const result = childProcess.spawnSync(process.execPath, [path.join(import.meta.dirname, '../oom/make-repo.mjs'), dir, '1'], {
    env: { ...process.env, PATH: '' },
    encoding: 'utf8',
  });
  assert.notEqual(result.status, 0);
  assert.equal(fs.readFileSync(marker, 'utf8'), 'original');
  assert.match(result.stderr, /empty folder/);
});

test('release arguments reach the installed Tauri CLI without a shell', async (t) => {
  const calls = [];
  t.mock.method(childProcess, 'spawnSync', (program, args, options) => {
    calls.push({ program, args, options });
    return { status: 0, stdout: '/work/cogit' };
  });
  syncBuiltinESMExports();
  const argv = process.argv;
  const config = 'folder with spaces & punctuation/config.json';
  process.argv = [process.execPath, 'build-agent.mjs', '--release', '--config', config];
  t.after(() => {
    process.argv = argv;
    t.mock.restoreAll();
    syncBuiltinESMExports();
  });
  await import('../build-agent.mjs');
  const cli = calls.at(-1);
  assert.equal(cli.program, process.execPath);
  assert.ok(!cli.options.shell);
  assert.deepEqual(cli.args.slice(1), ['build', '--config', config]);
  assert.equal(cli.options.env.COGIT_REQUIRE_AGENT, '1');
});

test('the local signing helper builds without secrets and fails closed on a signal', async (t) => {
  const dir = fixture(t);
  fs.mkdirSync(path.join(dir, '.cogit'));
  fs.writeFileSync(path.join(dir, '.cogit/cogit-updater.key'), 'fixture');
  const env = process.env;
  process.env = { ...env, USERPROFILE: dir, TAURI_SIGNING_PRIVATE_KEY: 'ambient' };
  const calls = [];
  t.mock.method(childProcess, 'spawnSync', (program, args, options) => {
    calls.push({ program, args, options });
    return { status: calls.length === 1 ? 0 : null };
  });
  t.mock.method(process, 'exit', (code) => { throw new Error(`exit ${code}`); });
  syncBuiltinESMExports();
  t.after(() => {
    process.env = env;
    t.mock.restoreAll();
    syncBuiltinESMExports();
  });
  await assert.rejects(import('../build-release.mjs'), /exit 1/);
  assert.equal(calls.length, 2);
  assert.equal(calls[0].options.env.TAURI_SIGNING_PRIVATE_KEY, undefined);
  assert.ok(calls[0].args.includes('--no-bundle'));
  assert.equal(calls[1].options.env.TAURI_SIGNING_PRIVATE_KEY, 'fixture');
  assert.ok(calls[1].args.includes('bundle'));
  for (const call of calls) {
    assert.equal(call.program, process.execPath);
    assert.ok(!call.options.shell);
  }
});
