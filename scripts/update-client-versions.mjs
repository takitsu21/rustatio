#!/usr/bin/env node

import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import process from 'node:process';

const KNOWN_CLIENTS = [
  'utorrent',
  'qbittorrent',
  'transmission',
  'deluge',
  'bittorrent',
  'rtorrent',
];
const MAX_VERSIONS = 200;
const VERSION = /^\d+(?:\.\d+){1,3}$/;
const DEFAULT_CURRENT = 'crates/rustatio-core/client-versions.json';
const DEFAULT_FALLBACK = 'crates/rustatio-core/client-versions.json';

if (process.argv.includes('--self-test')) {
  selfTest();
  console.log('client version script tests passed');
} else {
  await main();
}

async function main() {
  const args = parseArgs(process.argv.slice(2));
  const currentPath = args.current ?? DEFAULT_CURRENT;
  const outputPath = args.output ?? currentPath;
  const fallbackPath = args.fallback ?? DEFAULT_FALLBACK;

  const fallback = await readCatalog(fallbackPath);
  validate(fallback);

  let current = null;
  try {
    current = await readCatalog(currentPath);
  } catch (error) {
    console.warn(`Ignoring unreadable current catalog: ${error.message}`);
  }

  const clients = mergeCatalogs(fallback, current);
  const sources = [
    { id: 'qbittorrent', load: () => githubReleases('qbittorrent/qBittorrent') },
    { id: 'transmission', load: () => githubReleases('transmission/transmission') },
    { id: 'deluge', load: () => pypiReleases('deluge') },
    { id: 'rtorrent', load: () => githubTags('rakshasa/rtorrent') },
  ];

  for (const source of sources) {
    const client = clients.find(item => item.id === source.id);
    if (!client) continue;

    try {
      mergeVersions(client, await source.load());
    } catch (error) {
      console.warn(`Skipping ${source.id}: ${error.message}`);
    }
  }

  for (const client of clients) {
    client.versions = sortVersions(client.versions);
    const latest = client.versions[0];
    if (latest) client.default_version = latest;
  }

  const changed = !current || JSON.stringify(clients) !== JSON.stringify(current.clients);
  const baseRevision = Math.max(current?.revision ?? 0, fallback.revision);
  const next = {
    schema: fallback.schema,
    revision: changed ? baseRevision + 1 : baseRevision,
    generated_at: changed
      ? new Date().toISOString()
      : (current?.generated_at ?? fallback.generated_at),
    clients,
  };

  validate(next);
  await writeFile(outputPath, `${JSON.stringify(next, null, 2)}\n`);

  if (changed) {
    console.log(`Updated client catalog to revision ${next.revision}`);
  } else {
    console.log('No client version changes');
  }
}

async function readCatalog(path) {
  return JSON.parse(await readFile(path, 'utf8'));
}

function parseArgs(argv) {
  const parsed = {};
  for (let index = 0; index < argv.length; index += 1) {
    const key = argv[index];
    if (key !== '--current' && key !== '--output' && key !== '--fallback') {
      throw new Error(`unknown argument ${key}`);
    }
    const value = argv[index + 1];
    if (!value) throw new Error(`missing value for ${key}`);
    parsed[key.slice(2)] = value;
    index += 1;
  }
  return parsed;
}

async function githubReleases(repo) {
  const response = await github(`https://api.github.com/repos/${repo}/releases?per_page=100`);
  return response
    .filter(release => !release.prerelease && !release.draft)
    .map(release => normalizeTag(release.tag_name))
    .filter(isStable);
}

async function githubTags(repo) {
  const response = await github(`https://api.github.com/repos/${repo}/tags?per_page=100`);
  return response.map(tag => normalizeTag(tag.name)).filter(isStable);
}

async function pypiReleases(name) {
  const response = await fetch(`https://pypi.org/pypi/${name}/json`, {
    signal: AbortSignal.timeout(20000),
  });
  if (!response.ok) throw new Error(`PyPI returned ${response.status}`);
  const body = await response.json();
  return Object.keys(body.releases ?? {}).filter(isStable);
}

async function github(url) {
  const headers = {
    Accept: 'application/vnd.github+json',
    'User-Agent': 'rustatio-client-versions',
  };
  if (process.env.GITHUB_TOKEN) {
    headers.Authorization = `Bearer ${process.env.GITHUB_TOKEN}`;
  }

  const response = await fetch(url, { headers, signal: AbortSignal.timeout(20000) });
  if (!response.ok) throw new Error(`GitHub returned ${response.status}`);
  return response.json();
}

function normalizeTag(tag) {
  return String(tag)
    .trim()
    .replace(/^release[-_/]/i, '')
    .replace(/^v/i, '');
}

function isStable(version) {
  return VERSION.test(version);
}

function mergeCatalogs(fallback, current) {
  const currentById = new Map(
    (current?.clients ?? [])
      .filter(client => client && KNOWN_CLIENTS.includes(client.id))
      .map(client => [client.id, client])
  );

  return fallback.clients.map(base => {
    const overlay = currentById.get(base.id);
    if (!overlay) return { ...base, versions: sortVersions(base.versions) };

    return {
      ...base,
      ...overlay,
      id: base.id,
      name: typeof overlay.name === 'string' && overlay.name.trim() ? overlay.name : base.name,
      default_port: Number.isInteger(overlay.default_port) ? overlay.default_port : base.default_port,
      versions: sortVersions([
        ...(base.versions ?? []),
        ...(Array.isArray(overlay.versions) ? overlay.versions : []),
      ]),
    };
  });
}

function mergeVersions(client, upstream) {
  const existing = new Set(client.versions);
  const highest = sortVersions(client.versions)[0];
  const additions = sortVersions(upstream).filter(
    version => !existing.has(version) && (!highest || compareVersions(version, highest) > 0)
  );

  if (additions.length > 0) {
    client.versions = sortVersions([...client.versions, ...additions]);
  }
}

function sortVersions(versions) {
  return [...new Set((versions ?? []).filter(isStable))].sort((left, right) =>
    compareVersions(right, left)
  );
}

function compareVersions(left, right) {
  const leftParts = left.split('.').map(Number);
  const rightParts = right.split('.').map(Number);
  const length = Math.max(leftParts.length, rightParts.length);

  for (let index = 0; index < length; index += 1) {
    const diff = (leftParts[index] ?? 0) - (rightParts[index] ?? 0);
    if (diff !== 0) return diff;
  }

  return 0;
}

function validate(catalog, { complete = true } = {}) {
  if (catalog.schema !== 1) throw new Error(`unsupported schema ${catalog.schema}`);
  if (!Array.isArray(catalog.clients) || catalog.clients.length === 0) {
    throw new Error('catalog has no clients');
  }

  const ids = new Set();
  for (const client of catalog.clients) {
    if (!KNOWN_CLIENTS.includes(client.id)) throw new Error(`unknown client ${client.id}`);
    if (ids.has(client.id)) throw new Error(`duplicate client ${client.id}`);
    ids.add(client.id);

    if (typeof client.name !== 'string' || !client.name.trim()) {
      throw new Error(`${client.id} has no name`);
    }
    if (!Array.isArray(client.versions) || client.versions.length === 0) {
      throw new Error(`${client.id} has no versions`);
    }
    if (client.versions.length > MAX_VERSIONS) {
      throw new Error(`${client.id} has too many versions`);
    }
    if (!client.versions.every(isStable)) {
      throw new Error(`${client.id} has an invalid version`);
    }
    if (!client.versions.includes(client.default_version)) {
      throw new Error(`${client.id} default version is not listed`);
    }
    if (client.versions[0] !== client.default_version) {
      throw new Error(`${client.id} default version is not the newest`);
    }
    for (let index = 1; index < client.versions.length; index += 1) {
      if (compareVersions(client.versions[index - 1], client.versions[index]) < 0) {
        throw new Error(`${client.id} versions are not newest first`);
      }
    }
    if (!Number.isInteger(client.default_port) || client.default_port <= 0 || client.default_port > 65535) {
      throw new Error(`${client.id} has an invalid port`);
    }
  }

  if (complete) {
    for (const id of KNOWN_CLIENTS) {
      if (!ids.has(id)) throw new Error(`catalog is missing client ${id}`);
    }
  }
}

function selfTest() {
  assert.equal(normalizeTag('release-5.3.1'), '5.3.1');
  assert.equal(normalizeTag('v0.16.29'), '0.16.29');
  assert.equal(compareVersions('5.3.10', '5.3.9'), 1);
  assert.deepEqual(sortVersions(['5.3.0', '5.3.1', '5.2.4']), ['5.3.1', '5.3.0', '5.2.4']);

  const client = { ...minimalClient('qbittorrent'), versions: ['5.3.0'] };
  mergeVersions(client, ['5.3.1', '5.3.0', '5.2.4']);
  assert.deepEqual(client.versions, ['5.3.1', '5.3.0']);

  const fallback = {
    schema: 1,
    revision: 1,
    generated_at: '',
    clients: [{ ...minimalClient('qbittorrent'), default_version: '5.3.0', versions: ['5.3.0'] }],
  };
  const current = {
    schema: 1,
    revision: 2,
    generated_at: '',
    clients: [{ ...minimalClient('qbittorrent'), default_version: '5.3.1', versions: ['5.3.1'] }],
  };
  const merged = mergeCatalogs(fallback, current);
  assert.deepEqual(merged[0].versions, ['5.3.1', '5.3.0']);

  const complete = {
    schema: 1,
    revision: 1,
    generated_at: '',
    clients: KNOWN_CLIENTS.map(minimalClient),
  };
  validate(complete);
  assert.throws(
    () => validate({ ...complete, clients: complete.clients.slice(1) }),
    /missing client/
  );
  assert.throws(
    () =>
      validate({
        ...complete,
        clients: [{ ...minimalClient('qbittorrent'), versions: Array.from({ length: 201 }, (_, index) => `9.9.${200 - index}`) }],
      }),
    /too many versions/
  );
}

function minimalClient(id) {
  return {
    id,
    name: id,
    default_version: '1.0.0',
    versions: ['1.0.0'],
    default_port: 6881,
  };
}
