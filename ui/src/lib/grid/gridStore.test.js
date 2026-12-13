import assert from 'node:assert/strict';
import test from 'node:test';
import { applyResult, mergeGridSummary } from './gridUpdates.js';
import { getGridIssue } from '../core/status.js';

test('partial pause failure marks only the failed row and clears on retry', () => {
  const rows = [{ id: '1' }, { id: '2' }, { id: '3' }];
  const result = { succeeded: [1], failed: [{ id: 2, error: 'Pause failed' }] };
  const { updated, successful } = applyResult(rows, ['1', '2'], result);
  assert.deepEqual(successful, ['1']);
  assert.equal(getGridIssue(updated[0]), null);
  assert.equal(getGridIssue(updated[1]).statusMessage, 'Pause failed');
  assert.equal(updated[2], rows[2]);
  const pushed = mergeGridSummary(updated[1], { id: '2', state: 'running' });
  assert.equal(getGridIssue(pushed).statusType, 'error');
  const retry = applyResult([pushed], ['2'], { succeeded: [2], failed: [] });
  assert.equal(getGridIssue(retry.updated[0]), null);
});

test('a healthy SSE summary clears omitted tracker errors and retry times', () => {
  const row = { id: '1', trackerError: 'Tracker unavailable', trackerRetryAtMs: 1 };
  const healthy = mergeGridSummary(row, { id: '1', state: 'running' });
  assert.equal(getGridIssue(healthy), null);
  const next = mergeGridSummary(healthy, { id: '1', trackerError: 'Tracker unavailable' });
  assert.equal(getGridIssue(next).statusMessage, 'Tracker unavailable');
});

import {
  UNTAGGED_FILTER_VALUE,
  applyAllGridFilters,
  applyBaseGridFilters,
  buildStateFilterEntries,
  buildTagFilterEntries,
} from './gridFilters.js';

test('applyBaseGridFilters keeps search, state, and tag behavior', () => {
  const instances = [
    {
      name: 'Alpha',
      infoHash: 'abc123',
      tags: ['movie'],
      state: 'running',
    },
    {
      name: 'Beta',
      infoHash: 'def456',
      tags: ['tv'],
      state: 'stopped',
    },
  ];

  assert.equal(
    applyBaseGridFilters(instances, {
      search: 'alp',
      stateFilter: 'all',
      tagFilter: [],
    }).length,
    1
  );

  assert.equal(
    applyBaseGridFilters(instances, {
      search: '',
      stateFilter: 'stopped',
      tagFilter: [],
    })[0].name,
    'Beta'
  );

  assert.equal(
    applyBaseGridFilters(instances, {
      search: '',
      stateFilter: 'all',
      tagFilter: ['movie'],
    })[0].name,
    'Alpha'
  );
});

test('applyAllGridFilters supports multi-select tags and trackers', () => {
  const instances = [
    {
      name: 'Alpha',
      infoHash: 'abc123',
      tags: ['movie'],
      state: 'running',
      primaryTrackerHost: 'c411.org',
    },
    {
      name: 'Beta',
      infoHash: 'def456',
      tags: ['tv'],
      state: 'stopped',
      primaryTrackerHost: 'nyaa.tracker.wf',
    },
    {
      name: 'Gamma',
      infoHash: 'ghi789',
      tags: [],
      state: 'running',
      primaryTrackerHost: 'open.stealth.si',
    },
  ];

  const result = applyAllGridFilters(instances, {
    search: '',
    stateFilter: 'all',
    tagFilter: ['movie', 'tv'],
    trackerFilter: ['c411.org', 'nyaa.tracker.wf'],
  });

  assert.deepEqual(
    result.map(instance => instance.name),
    ['Alpha', 'Beta']
  );
});

test('applyBaseGridFilters matches untagged torrents when selected', () => {
  const result = applyBaseGridFilters(
    [
      { name: 'Alpha', infoHash: 'a', tags: ['movie'], state: 'running' },
      { name: 'Beta', infoHash: 'b', tags: [], state: 'stopped' },
    ],
    {
      search: '',
      stateFilter: 'all',
      tagFilter: [UNTAGGED_FILTER_VALUE],
    }
  );

  assert.deepEqual(
    result.map(instance => instance.name),
    ['Beta']
  );
});

test('buildStateFilterEntries returns ordered state counts', () => {
  assert.deepEqual(
    buildStateFilterEntries([
      { state: 'stopped' },
      { state: 'running' },
      { state: 'running' },
      { state: 'idle' },
    ]),
    [
      { value: 'running', count: 2 },
      { value: 'idle', count: 1 },
      { value: 'stopped', count: 1 },
    ]
  );
});

test('buildTagFilterEntries aggregates and searches tags', () => {
  assert.deepEqual(
    buildTagFilterEntries(
      [{ tags: ['movie', 'anime'] }, { tags: [] }, { tags: ['movie'] }, { tags: ['tv'] }],
      { tagSearch: 'mo' }
    ),
    [{ value: 'movie', label: 'movie', count: 2 }]
  );
});

test('buildTagFilterEntries includes untagged row', () => {
  assert.deepEqual(buildTagFilterEntries([{ tags: [] }, { tags: ['movie'] }, { tags: [] }]), [
    {
      value: UNTAGGED_FILTER_VALUE,
      label: 'Untagged',
      count: 2,
      muted: true,
    },
    {
      value: 'movie',
      label: 'movie',
      count: 1,
    },
  ]);
});
