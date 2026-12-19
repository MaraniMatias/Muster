import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

const script = fileURLToPath(new URL('./perf-native.sh', import.meta.url));
const cargo = ['run', '1.100.1', 'cargo', 'test', '--locked', '-p', 'muster'];
const lifecycle = 'an_unmounted_view_coalesces_output_and_does_not_retain_its_session';

function run(t, args, failFilter = '') {
  const bin = mkdtempSync(path.join(tmpdir(), 'muster-perf-'));
  t.after(() => rmSync(bin, { recursive: true, force: true }));
  writeFileSync(path.join(bin, 'rustup'), `#!/bin/sh
if [ "$3" = rustc ]; then echo 'test compiler'; exit 0; fi
printf '%s\\0' "$@" >&2
printf '\\n' >&2
if [ "$8" = "$FAIL_FILTER" ]; then exit 23; fi
`, { mode: 0o755 });
  // Use the system Bash (3.2 on macOS), not a newer one from the user's PATH.
  return spawnSync('/bin/bash', [script, ...args], {
    encoding: 'utf8',
    env: { PATH: `${bin}:/usr/bin:/bin:/usr/sbin`, FAIL_FILTER: failFilter },
  });
}

for (const profile of ['debug', 'release']) {
  test(`native perf runs both ${profile} checks and forwards filters only to perf`, t => {
    const filters = ['--skip', 'two words'];
    const debug = profile === 'debug';
    const result = run(t, debug ? ['--debug', ...filters] : filters);
    assert.equal(result.status, 0, result.stderr);
    assert.ok(result.stdout.includes(`profile   : ${profile}\n`));
    const flags = debug ? [] : ['--release'];
    assert.deepEqual(result.stderr.trimEnd().split('\n').map(line => line.split('\0').slice(0, -1)), [
      [...cargo, 'perf::', ...flags, '--', '--ignored', '--nocapture', '--test-threads=1', ...filters],
      [...cargo, lifecycle, ...flags, '--', '--test-threads=1'],
    ]);
  });
}

test('native perf stops at the first failed check and returns its status', t => {
  const result = run(t, ['--debug'], 'perf::');
  assert.equal(result.status, 23, result.stderr);
  assert.ok(!result.stderr.includes(lifecycle));
});
