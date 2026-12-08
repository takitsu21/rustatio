#!/usr/bin/env node

import assert from "node:assert/strict";
import { readFile, writeFile } from "node:fs/promises";
import process from "node:process";

const KNOWN_CLIENTS = new Set([
  "utorrent",
  "qbittorrent",
  "transmission",
  "deluge",
  "bittorrent",
  "rtorrent",
]);

const VERSION = /^\d+(?:\.\d+){1,3}$/;

if (process.argv.includes("--self-test")) {
  selfTest();
} else {
  await main();
}

async function main() {
  const args = parseArgs(process.argv.slice(2));
  const currentPath =
    args.current ?? "crates/rustatio-core/client-versions.json";
  const outputPath = args.output ?? currentPath;

  const current = JSON.parse(await readFile(currentPath, "utf8"));
  validate(current);

  const clients = current.clients.map((client) => ({
    ...client,
    versions: [...client.versions],
  }));

  const sources = [
    {
      id: "qbittorrent",
      load: () => githubReleases("qbittorrent/qBittorrent"),
    },
    {
      id: "transmission",
      load: () => githubReleases("transmission/transmission"),
    },
    { id: "deluge", load: () => pypiReleases("deluge") },
    { id: "rtorrent", load: () => githubTags("rakshasa/rtorrent") },
  ];

  for (const source of sources) {
    const client = clients.find((item) => item.id === source.id);
    if (!client) continue;

    try {
      const versions = await source.load();
      mergeVersions(client, versions);
    } catch (error) {
      console.warn(`Skipping ${source.id}: ${error.message}`);
    }
  }

  for (const client of clients) {
    client.versions = sortVersions(client.versions);
    const latest = client.versions[0];
    if (latest) client.default_version = latest;
  }

  const changed = JSON.stringify(clients) !== JSON.stringify(current.clients);
  const next = {
    ...current,
    revision: changed ? current.revision + 1 : current.revision,
    generated_at: changed ? new Date().toISOString() : current.generated_at,
    clients,
  };

  validate(next);
  await writeFile(outputPath, `${JSON.stringify(next, null, 2)}\n`);

  if (changed) {
    console.log(`Updated client catalog to revision ${next.revision}`);
  } else {
    console.log("No client version changes");
  }
}

function parseArgs(argv) {
  const parsed = {};
  for (let index = 0; index < argv.length; index += 1) {
    const key = argv[index];
    if (key !== "--current" && key !== "--output") {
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
  const response = await github(
    `https://api.github.com/repos/${repo}/releases?per_page=100`,
  );
  return response
    .filter((release) => !release.prerelease && !release.draft)
    .map((release) => normalizeTag(release.tag_name))
    .filter(isStable);
}

async function githubTags(repo) {
  const response = await github(
    `https://api.github.com/repos/${repo}/tags?per_page=100`,
  );
  return response.map((tag) => normalizeTag(tag.name)).filter(isStable);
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
    Accept: "application/vnd.github+json",
    "User-Agent": "rustatio-client-versions",
  };
  if (process.env.GITHUB_TOKEN) {
    headers.Authorization = `Bearer ${process.env.GITHUB_TOKEN}`;
  }

  const response = await fetch(url, {
    headers,
    signal: AbortSignal.timeout(20000),
  });
  if (!response.ok) throw new Error(`GitHub returned ${response.status}`);
  return response.json();
}

function normalizeTag(tag) {
  return String(tag)
    .trim()
    .replace(/^release[-_/]/i, "")
    .replace(/^v/i, "");
}

function isStable(version) {
  return VERSION.test(version);
}

function mergeVersions(client, upstream) {
  const existing = new Set(client.versions);
  const highest = sortVersions(client.versions)[0];
  const additions = upstream.filter((version) => {
    if (existing.has(version)) return false;
    if (!highest) return true;
    return compareVersions(version, highest) > 0;
  });

  if (additions.length === 0) return;
  client.versions = sortVersions([...client.versions, ...additions]);
}

function sortVersions(versions) {
  return [...new Set(versions)].sort((left, right) =>
    compareVersions(right, left),
  );
}

function compareVersions(left, right) {
  const leftParts = left.split(".").map(Number);
  const rightParts = right.split(".").map(Number);
  const length = Math.max(leftParts.length, rightParts.length);

  for (let index = 0; index < length; index += 1) {
    const diff = (leftParts[index] ?? 0) - (rightParts[index] ?? 0);
    if (diff !== 0) return diff;
  }

  return 0;
}

function selfTest() {
  assert.equal(normalizeTag("release-5.3.1"), "5.3.1");
  assert.equal(normalizeTag("v0.16.29"), "0.16.29");
  assert.ok(compareVersions("5.10.0", "5.9.0") > 0);
  assert.deepEqual(sortVersions(["5.3.0", "5.3.1", "5.2.4"]), [
    "5.3.1",
    "5.3.0",
    "5.2.4",
  ]);

  const client = {
    id: "qbittorrent",
    default_version: "5.3.0",
    versions: ["5.3.0"],
    default_port: 6881,
  };

  mergeVersions(client, ["5.3.1", "5.3.0"]);
  assert.deepEqual(client.versions, ["5.3.1", "5.3.0"]);
  mergeVersions(client, ["5.2.4"]);
  assert.deepEqual(client.versions, ["5.3.1", "5.3.0"]);

  const catalog = {
    schema: 1,
    clients: [
      {
        id: "qbittorrent",
        name: "qBittorrent",
        default_version: "5.3.1",
        versions: ["5.3.1"],
        default_port: 6881,
      },
    ],
  };

  assert.doesNotThrow(() => validate(catalog));
  assert.throws(
    () =>
      validate({
        ...catalog,
        clients: [{ ...catalog.clients[0], default_version: "5.3.0" }],
      }),
    /default version/,
  );
  console.log("client version script tests passed");
}

function validate(catalog) {
  if (catalog.schema !== 1)
    throw new Error(`unsupported schema ${catalog.schema}`);
  if (!Array.isArray(catalog.clients) || catalog.clients.length === 0) {
    throw new Error("catalog has no clients");
  }

  const ids = new Set();
  for (const client of catalog.clients) {
    if (!KNOWN_CLIENTS.has(client.id))
      throw new Error(`unknown client ${client.id}`);
    if (ids.has(client.id)) throw new Error(`duplicate client ${client.id}`);
    ids.add(client.id);

    if (!Array.isArray(client.versions) || client.versions.length === 0) {
      throw new Error(`${client.id} has no versions`);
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
    if (!Number.isInteger(client.default_port) || client.default_port <= 0) {
      throw new Error(`${client.id} has an invalid port`);
    }
  }
}
