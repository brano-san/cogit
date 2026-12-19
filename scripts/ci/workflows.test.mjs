// Rules for .github/workflows/*.yml and .github/actions/**/action.yml (doc/12-risks.md, BR-03):
// third-party actions are pinned by commit SHA, and secrets are read only in a step's `env:`.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';

const root = path.join(import.meta.dirname, '..', '..', '.github');

function files() {
  const out = [];
  for (const f of fs.readdirSync(path.join(root, 'workflows'))) {
    if (f.endsWith('.yml')) out.push(path.join(root, 'workflows', f));
  }
  const walk = (dir) => {
    for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
      if (e.isDirectory()) walk(path.join(dir, e.name));
      else if (e.name === 'action.yml') out.push(path.join(dir, e.name));
    }
  };
  walk(path.join(root, 'actions'));
  return out;
}

const indent = (line) => line.length - line.trimStart().length;

const release = fs.readFileSync(path.join(root, 'workflows/release.yml'), 'utf8');

test('portable README explains where saved credentials travel', () => {
  assert.match(release, /Cogit-data\\config\\passwords\.json/);
  assert.match(release, /master password/);
  assert.doesNotMatch(release, /Windows Credential Manager/);
});

test('release tags enter the validation shell only as data', () => {
  const meta = release.slice(release.indexOf('  meta:'), release.indexOf('  ci:'));
  assert.doesNotMatch(meta.slice(meta.indexOf('run: |')).split(/^      - /m)[0], /\$\{\{/);
  assert.match(meta, /TAG: \$\{\{ inputs\.tag \|\| github\.ref_name \}\}/);
  assert.match(meta, /tag="\$TAG"/);
});

test('release builds the checked commit and stops on a moved tag before running publication scripts', () => {
  assert.match(release, /commit=\$\(git rev-parse --verify HEAD\)\s+echo "commit=\$commit" >> "\$GITHUB_OUTPUT"/);
  const jobs = release.slice(release.indexOf('  ci:'));
  assert.equal(jobs.match(/ref: \$\{\{ needs\.meta\.outputs\.commit \}\}/g)?.length, 3);
  assert.match(release, /commit: \$\{\{ steps\.source\.outputs\.commit \}\}/);
  const publish = release.slice(release.indexOf('  publish:'));
  assert.match(publish, /ref: refs\/tags\/\$\{\{ needs\.meta\.outputs\.tag \}\}/);
  assert.match(publish.slice(0, publish.indexOf('node ../scripts')), /EXPECTED: \$\{\{ needs\.meta\.outputs\.commit \}\}[\s\S]*git rev-parse HEAD\)" = "\$EXPECTED"/);
});

test('the Windows signing certificate is imported after the build and its temporary file always removed', () => {
  const imported = release.indexOf('Import-PfxCertificate');
  for (const step of ['Build the executable', 'Make the portable executable']) {
    assert.ok(release.indexOf(step) >= 0 && release.indexOf(step) < imported);
  }
  assert.ok(imported < release.indexOf('Sign and zip the portable'));
  assert.match(release, /finally \{\s+Remove-Item -LiteralPath \$pfx/);
});

test('each platform builds the program once and flags copies as portable before signing or packing them', () => {
  const build = release.slice(release.indexOf('  build:'), release.indexOf('  publish:'));
  assert.equal(build.match(/npm run tauri build/g)?.length, 1);
  assert.doesNotMatch(build, /--features portable/);
  const windows = build.indexOf('mark-portable.mjs portable/Cogit/cogit.exe');
  assert.ok(build.indexOf('cp target/release/cogit.exe portable') < windows);
  assert.ok(windows < build.indexOf('Bundle installers and packages'));
  assert.ok(windows < build.indexOf('Sign and zip the portable'));
  const linux = build.indexOf('mark-portable.mjs target/release/cogit\n');
  assert.ok(build.indexOf('--bundles deb') < linux);
  assert.ok(linux < build.indexOf('--bundles appimage'));
});

test('builds start beside the agent job and wait for it only before the crate that embeds it', () => {
  const build = release.slice(release.indexOf('  build:'), release.indexOf('  publish:'));
  assert.match(build, /\n    needs: meta\n/);
  assert.match(build, /actions: read/);
  const steps = ['cargo build --locked --release --lib -p cogit --features tauri/custom-protocol',
    'name: Wait for the agent', 'name: cogit-agent-linux-x64', 'COGIT_REQUIRE_AGENT=1', 'npm run tauri build'];
  const at = steps.map((step) => build.indexOf(step));
  assert.ok(at.every((index, i) => index >= 0 && (i === 0 || at[i - 1] < index)), String(at));
  assert.match(build, /select\(\.name == "Agent \(linux-x64 musl\)"\)/);
  assert.match(release, /\n  agent:\n    name: Agent \(linux-x64 musl\)\n/);
});

test('Rust caches are saved from master pushes only, which every ref can restore', () => {
  for (const action of ['setup', 'musl']) {
    const text = fs.readFileSync(path.join(root, 'actions', action, 'action.yml'), 'utf8');
    assert.match(text, /cache-save-if: \$\{\{ github\.ref == 'refs\/heads\/master' \}\}/);
  }
});

test('the fuzz workflow runs every fuzz target and nothing waits for it', () => {
  const fuzz = fs.readFileSync(path.join(root, 'workflows/fuzz.yml'), 'utf8');
  const manifest = fs.readFileSync(path.join(root, '..', 'fuzz', 'Cargo.toml'), 'utf8');
  const bins = [...manifest.matchAll(/\[\[bin\]\]\s+name = "([^"]+)"/g)].map((m) => m[1]).sort();
  const matrix = fuzz.match(/target: \[([^\]]+)\]/)[1].split(',').map((t) => t.trim()).sort();
  assert.deepEqual(matrix, bins);
  assert.doesNotMatch(release, /fuzz/i);
  assert.doesNotMatch(fs.readFileSync(path.join(root, 'workflows/ci.yml'), 'utf8'), /fuzz/i);
});

test('signed Windows uploads check the archived portable application and selected installers', () => {
  const collect = release.slice(release.indexOf('      - name: Collect and rename'));
  const verify = collect.slice(0, collect.indexOf('      - uses: actions/upload-artifact'));
  assert.match(verify, /if: runner.os == 'Windows' && env.HAS_WINDOWS_CERT == 'true'/);
  assert.match(verify, /Get-AuthenticodeSignature -LiteralPath/);
  assert.match(verify, /Status -ne 'Valid'/);
  assert.match(verify, /SignerCertificate.Thumbprint -ne \$env:CERT_THUMBPRINT/);
  assert.match(verify, /Expand-Archive .*_portable\.zip[\s\S]*Assert-Signed .*Cogit\\cogit\.exe/);
  assert.match(verify, /Assert-Signed .*-setup\.exe/);
  assert.match(verify, /if .*BUNDLES.*'msi'.*\s+Assert-Signed .*\.msi/);
});

test('release mutations recheck the remote tag against the build commit', () => {
  const publish = release.slice(release.indexOf('      - name: Create or update'));
  assert.match(publish, /EXPECTED: \$\{\{ needs\.meta\.outputs\.commit \}\}/);
  assert.match(publish, /gh api "repos\/\$GH_REPO\/commits\/tags\/\$TAG" --jq .sha.* = "\$EXPECTED"/);
  assert.match(publish, /verify_tag\s+if gh release view/);
  assert.match(publish, /verify_tag\s+gh release upload/);
  assert.match(publish, /verify_tag\s+gh release edit/);
});

test('checkout leaves no persisted credentials for subsequent scripts', () => {
  for (const file of files()) {
    const steps = fs.readFileSync(file, 'utf8').split(/^\s*- uses: actions\/checkout@/m).slice(1);
    for (const step of steps) {
      assert.match(step.split(/^\s*-/m)[0], /persist-credentials: false/);
    }
  }
});

test('only packaging and signing receive the updater key', () => {
  const steps = release.split(/^      - /m).filter((step) => step.includes('TAURI_SIGNING_PRIVATE_KEY:'));
  assert.equal(steps.length, 2);
  for (const step of steps) {
    assert.doesNotMatch(step, /\b(?:npm|npx|cargo)\b|tauri\.js build|--password/);
    assert.match(step, /tauri\.js bundle/);
  }
  assert.match(release, /signer sign --app-version "\$VERSION" "\$deb"/);
  assert.doesNotMatch(release.slice(release.indexOf('  publish:'), release.indexOf('      - name: Create or update')), /GH_TOKEN:/);
});

test('every remote action is pinned to a full commit SHA', () => {
  for (const file of files()) {
    for (const line of fs.readFileSync(file, 'utf8').split('\n')) {
      const m = line.match(/^\s*(?:-\s+)?uses:\s*(\S+)/);
      if (!m || m[1].startsWith('./')) continue;
      assert.match(m[1], /@[0-9a-f]{40}$/, `${path.basename(file)}: ${m[1]} is not pinned by SHA`);
    }
  }
});

test('signed installer collection checks signatures before upload and publishing', () => {
  const collect = release.slice(release.indexOf('collect()'), release.indexOf('collect msi'));
  assert.match(collect, /HAS_UPDATER_KEY/);
  assert.match(collect, /appimage/);
  assert.match(collect, /grep -q .*"\$src\.sig"/);
  assert.match(collect, /exit 1/);
  assert.match(release.slice(release.indexOf('  publish:')), /HAS_UPDATER_KEY:/);
});

// A secret may be named only in a step's `env:` block; a job's `env:` holds only `secrets.X != ''`.
test('secrets reach only step env blocks, job env holds presence checks', () => {
  for (const file of files()) {
    const lines = fs.readFileSync(file, 'utf8').split('\n');
    let envIndent = -1; // indent of the `env:` key we are inside, or -1
    let inStep = false; // the current `env:` belongs to a step (`- ` item) rather than a job
    let stepIndent = -1;
    lines.forEach((line, i) => {
      if (/^\s*-\s/.test(line)) {
        stepIndent = indent(line);
        inStep = true;
      }
      if (/^\s{0,5}\w[\w-]*:\s*$/.test(line) && indent(line) <= 2) inStep = false; // a new job
      if (/^\s*env:\s*$/.test(line)) {
        envIndent = indent(line);
        return;
      }
      if (envIndent >= 0 && line.trim() !== '' && indent(line) <= envIndent) envIndent = -1;
      if (!/\$\{\{[^}]*secrets\./.test(line)) return;
      const where = `${path.basename(file)}:${i + 1}`;
      const inEnv = envIndent >= 0;
      const stepEnv = inEnv && envIndent > stepIndent && inStep;
      const presence = /secrets\.\w+\s*!=\s*''/.test(line);
      assert.ok(stepEnv || (inEnv && presence), `${where}: secret outside a step env: ${line.trim()}`);
    });
  }
});
