import assert from 'node:assert/strict';
import test from 'node:test';

import { parseCargoVersion } from './version.js';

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
