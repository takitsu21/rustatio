import assert from 'node:assert/strict';
import test from 'node:test';

import { parseCargoVersion } from './version.js';
import { desktopUpdate, installUpdate, serverUpdate, updateAction } from './updater.js';

test('header starts supported updates once and otherwise opens details or progress', () => {
  const desktop = { server: false };
  const standalone = { server: true, installable: true };
  for (const target of [desktop, standalone]) {
    assert.equal(updateAction(target), 'install');
    assert.equal(updateAction({ ...target, phase: 'Downloading' }), 'progress');
    assert.equal(updateAction({ ...target, installed: true }), 'details');
  }
  assert.equal(updateAction({ server: true, installable: false }), 'details');
});

test('desktop releases are rechecked on retry and stale handles are released', async () => {
  const closed = [];
  const release = version => ({ version, close: async () => closed.push(version) });
  const old = release('2.16.0');
  const fresh = release('2.16.0');
  const newer = release('2.17.0');
  assert.equal(await desktopUpdate(old, async () => fresh), fresh);
  assert.equal(await desktopUpdate(fresh, async () => newer), newer);
  assert.equal(await desktopUpdate(newer, async () => null), null);
  assert.deepEqual(closed, ['2.16.0', '2.16.0', '2.17.0']);
});

test('server updates only offer installation for a supported standalone release', () => {
  const status = { current: '2.9.0', latest: '2.10.0', installable: true };
  assert.equal(serverUpdate({ ...status, latest: null }), null);
  assert.equal(serverUpdate({ ...status, deployment: 'docker' }).installable, false);
  assert.equal(serverUpdate({ ...status, deployment: 'manual' }).installable, false);
  assert.equal(serverUpdate({ ...status, deployment: 'standalone' }).installable, true);
  assert.equal(
    serverUpdate({ ...status, deployment: 'standalone', installable: false }).installable,
    false
  );
});

test('install reports cumulative progress and restarts only after installation', async () => {
  const steps = [];
  const update = {
    async downloadAndInstall(send, options) {
      assert.equal(options.timeout, 300000);
      send({ event: 'Started', data: { contentLength: 200 } });
      send({ event: 'Progress', data: { chunkLength: 50 } });
      send({ event: 'Progress', data: { chunkLength: 70 } });
      send({ event: 'Finished' });
      steps.push('installed');
    },
  };
  await installUpdate(
    update,
    () => steps.push('restart'),
    (phase, progress) => steps.push(progress ?? phase)
  );
  assert.deepEqual(steps, [
    'Downloading',
    { percent: 25, received: 50, total: 200 },
    { percent: 60, received: 120, total: 200 },
    'Installing',
    'installed',
    'Restarting',
    'restart',
  ]);
});

test('portable updates use their own installer', async () => {
  const steps = [];
  const update = {
    downloadAndInstall: () => assert.fail('the plugin would run the app as an installer'),
  };
  await installUpdate(
    update,
    () => steps.push('restart'),
    phase => steps.push(phase),
    async send => {
      send({ event: 'Finished' });
      steps.push('replaced');
    }
  );
  assert.deepEqual(steps, ['Downloading', 'Installing', 'replaced', 'Restarting', 'restart']);
});

test('unknown download size stays indeterminate and failed installs never restart', async () => {
  const steps = [];
  const update = {
    async downloadAndInstall(send) {
      send({ event: 'Started', data: {} });
      send({ event: 'Progress', data: { chunkLength: 200 } });
      throw new Error('Permission denied');
    },
  };
  await assert.rejects(
    installUpdate(
      update,
      () => steps.push('restart'),
      (phase, percent) => steps.push(percent ?? phase)
    ),
    /Permission denied/
  );
  assert.deepEqual(steps, ['Downloading', { received: 200, total: undefined, percent: undefined }]);
});

test('parseCargoVersion reads the workspace package version', () => {
  const manifest = [
    '[workspace]',
    'members = ["crates/*"]',
    '',
    '[workspace.package]',
    'version = "2.15.1"',
    'edition = "2021"',
    '',
    '[profile.release]',
    'lto = true',
  ].join('\n');

  assert.equal(parseCargoVersion(manifest), '2.15.1');
});

test('parseCargoVersion ignores versions outside the workspace section', () => {
  const manifest = [
    '[package]',
    'version = "0.1.0"',
    '',
    '[workspace.package]',
    'version = "3.0.0"',
    '',
    '[dependencies]',
    'version = "9.9.9"',
  ].join('\n');

  assert.equal(parseCargoVersion(manifest), '3.0.0');
});

test('parseCargoVersion accepts CRLF manifests', () => {
  const manifest = '[workspace.package]\r\nversion = "2.15.1"\r\nedition = "2021"\r\n';

  assert.equal(parseCargoVersion(manifest), '2.15.1');
});

test('parseCargoVersion rejects a manifest without a workspace section', () => {
  const manifest = ['[package]', 'version = "1.0.0"'].join('\n');

  assert.throws(() => parseCargoVersion(manifest), /workspace/i);
});

test('parseCargoVersion rejects a workspace section without a version', () => {
  const manifest = ['[workspace.package]', 'edition = "2021"'].join('\n');

  assert.throws(() => parseCargoVersion(manifest), /version/i);
});
