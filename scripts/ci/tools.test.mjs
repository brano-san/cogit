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

test('npm release passes signing variables only to the installed bundle command', async (t) => {
  const calls = [];
  t.mock.method(childProcess, 'spawnSync', (program, args, options) => {
    calls.push({ program, args, options });
    return { status: 0, stdout: '/work/cogit' };
  });
  syncBuiltinESMExports();
  const argv = process.argv;
  const env = process.env;
  const script = JSON.parse(fs.readFileSync(path.join(import.meta.dirname, '../../package.json'))).scripts.release;
  assert.equal(script, 'node scripts/build-agent.mjs --release');
  process.env = {
    ...env, TAURI_SIGNING_PRIVATE_KEY: 'fixture', TAURI_SIGNING_PRIVATE_KEY_PASSWORD: 'pass',
    TAURI_SIGNING_PRIVATE_KEY_PATH: 'fixture-path',
  };
  const config = 'folder with spaces & punctuation/config.json';
  const common = ['--config', config, '--features', 'portable', '--bundles', 'nsis'];
  const buildOnly = ['--runner', 'cargo', '--ignore-version-mismatches', '--', '--locked'];
  process.argv = [process.execPath, 'build-agent.mjs', '--release', ...common, ...buildOnly];
  t.after(() => {
    process.argv = argv;
    process.env = env;
    t.mock.restoreAll();
    syncBuiltinESMExports();
  });
  await import('../build-agent.mjs');
  for (const { options } of calls.slice(0, -1)) {
    const child = options?.env ?? process.env;
    assert.ok(!Object.keys(child).some((k) => /^TAURI_SIGNING_PRIVATE_KEY/i.test(k)));
  }
  const build = calls.at(-2);
  assert.deepEqual(build.args.slice(1), ['build', '--no-bundle', ...common, ...buildOnly]);
  assert.equal(build.options.env.COGIT_AGENT_BIN, 'target/cogit-agent/cogit-agent');
  assert.equal(build.options.env.COGIT_REQUIRE_AGENT, '1');
  const cli = calls.at(-1);
  assert.equal(cli.program, process.execPath);
  assert.ok(!cli.options.shell);
  assert.deepEqual(cli.args.slice(1), ['bundle', ...common]);
  assert.equal(cli.options.env.TAURI_SIGNING_PRIVATE_KEY, 'fixture');
  assert.equal(cli.options.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD, 'pass');
  assert.equal(cli.options.env.COGIT_REQUIRE_AGENT, '1');
  calls.length = 0;
  const { buildAndBundle } = await import('../tauri-release.mjs');
  buildAndBundle(['--no-bundle', '--', '--locked'], process.env, () => assert.fail('signing requested'));
  assert.equal(calls.length, 1);
  assert.deepEqual(calls[0].args.slice(1), ['build', '--no-bundle', '--', '--locked']);
  assert.equal(calls[0].options.env.TAURI_SIGNING_PRIVATE_KEY, undefined);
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
