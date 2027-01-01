import assert from 'node:assert/strict';
import test from 'node:test';

import {
  describeLog,
  formatLogLine,
  groupActivity,
  matchesLog,
  redactSecrets,
  splitSource,
  torrentOf,
} from './logs.js';

test('splits the source label from the message', () => {
  assert.deepEqual(splitSource('[linux] Announcing'), { source: 'linux', text: 'Announcing' });
  assert.deepEqual(splitSource('State saved'), { source: '', text: 'State saved' });
});

test('keeps brackets that belong to the torrent name', () => {
  assert.deepEqual(splitSource('[[Group] Show [1080p]] Resuming'), {
    source: '[Group] Show [1080p]',
    text: 'Resuming',
  });
});

test('copes with names whose brackets are not balanced', () => {
  assert.deepEqual(splitSource('[a [b] text'), { source: 'a [b', text: 'text' });
  assert.deepEqual(splitSource('[1,2]'), { source: '', text: '[1,2]' });
});

test('keeps the torrent of a line when its instance gets another one', () => {
  const names = new Map([['7', 'New']]);
  assert.equal(torrentOf({ instance: '7', source: 'Old' }, names), 'Old');
  assert.equal(torrentOf({ instance: '7', source: '7' }, names), 'New');
  assert.equal(torrentOf({ instance: '7', source: 'Instance 7' }, names), 'New');
  assert.equal(torrentOf({ instance: '7', source: '' }, names), 'New');
  assert.equal(torrentOf({ instance: '8', source: '8' }, names), '');
  assert.equal(torrentOf({ instance: '', source: '' }, names), '');
});

test('filters by text in the source, the message or the detail', () => {
  const entry = { source: 'Linux', text: 'Tracker unavailable' };
  assert.equal(matchesLog(entry, ''), true);
  assert.equal(matchesLog(entry, ' linux '), true);
  assert.equal(matchesLog(entry, 'tracker'), true);
  assert.equal(matchesLog(entry, 'scrape'), false);
  assert.equal(matchesLog({ ...entry, detail: 'Ratio too low' }, 'ratio too'), true);
  assert.equal(matchesLog(entry, 'undefined'), false);
});

test('hides passkeys wherever they are', () => {
  const cases = {
    'Announcing to tracker: https://t.example:8080/s3cret/announce':
      'Announcing to tracker: https://t.example:8080/[hidden]',
    'x (https://t.example/announce?passkey=s3cret): refused':
      'x (https://t.example/[hidden]): refused',
    'udp://t.example?passkey=s3cret': 'udp://t.example/[hidden]',
    'socks5h://me:s3cret@proxy.example:1080 failed': 'socks5h://proxy.example:1080 failed',
    'Invalid passkey: s3cret': 'Invalid passkey: [hidden]',
    'Invalid passkey: "s3cret"': 'Invalid passkey: [hidden]',
    "Invalid passkey: 's3 cret', bye": 'Invalid passkey: [hidden], bye',
    'Invalid passkey: “s3cret”.': 'Invalid passkey: [hidden].',
    '{"passkey":"s3cret","ok":1}': '{"passkey":[hidden],"ok":1}',
    '{"passkey": "s3\\"cret"}': '{"passkey": [hidden]}',
    '{\\"passkey\\":\\"s3cret': '{\\"passkey\\":[hidden]',
    'starts with: "{"passkey":"s3cr...': 'starts with: "{"passkey":[hidden]',
    'a=1&torrent_pass=s3cret&b=2': 'a=1&torrent_pass=[hidden]&b=2',
    'Authorization: Bearer s3cret': 'Authorization: Bearer [hidden]',
    'Seeders: 2, Leechers: 3': 'Seeders: 2, Leechers: 3',
  };
  for (const [text, expected] of Object.entries(cases)) assert.equal(redactSecrets(text), expected);
});

test('formats a line for the clipboard', () => {
  assert.equal(
    formatLogLine({ timestamp: 0, level: 'warn', source: 'linux', text: 'Stopped' }),
    '1970-01-01T00:00:00.000Z WARN [linux] Stopped'
  );
});

const describe = (text, level = 'info') => describeLog({ level, source: 'linux', text });

test('explains the usual steps in plain words', () => {
  assert.deepEqual(describe('Started successfully. Seeders: 25, Leechers: 1, Interval: 1800s'), {
    kind: 'report',
    text: 'Connected to the tracker',
    detail: '25 seeders and 1 leecher on this torrent.',
  });
  assert.equal(describe('Stopping ratio faker').text, 'Stopped');
  assert.equal(
    describe('Target uploaded reached: 2147483700 >= 2147483648 bytes (cumulative)').detail,
    'Goal: 2 GB.'
  );
  assert.equal(describe('Target seed time reached: 5401s >= 5400s').detail, 'Goal: 1 h 30 min.');
});

test('shows a start under its own torrent, even with the wrong label in front', () => {
  const start = { kind: 'start', text: 'Started', source: '[Group] Show' };
  assert.deepEqual(describe('Starting ratio faker for torrent: [Group] Show'), start);
  assert.equal(
    describe('Restoring active ratio faker for torrent: Show').text,
    'Started again after a restart'
  );
});

test('names the torrent that was loaded, brackets included', () => {
  assert.equal(describe('Torrent loaded: Show (2024) (60 MB)').source, 'Show (2024)');
});

test('explains why the tracker failed and what happens next', () => {
  const failed = error =>
    describe(`Initial announce failed, will retry on next cycle: Tracker error: ${error}`, 'warn');

  const dns = failed(
    'HTTP error: error sending request for url (https://t.example/key/announce): client error (Connect): dns error: x'
  );
  assert.equal(dns.kind, 'warn');
  assert.equal(dns.text, 'Could not reach the tracker');
  assert.match(dns.detail, /address was not found.*try again on its own/);

  assert.equal(failed('HTTP error: HTTP status: 403 Forbidden').text, 'The tracker refused access');
  assert.match(failed('Tracker returned error: Ratio too low').detail, /“Ratio too low”/);
  assert.match(
    failed('Tracker returned error: Visit https://t.example/key/announce').detail,
    /“Visit https:\/\/t\.example\/\[hidden\]”/
  );
  assert.doesNotMatch(failed('odd (https://t.example/key/announce)').detail, /key/);
});

test('blames the proxy, not the tracker, when the proxy fails', () => {
  const failed = error =>
    describe(
      `Initial announce failed, stopping faker: Tracker error: Proxy error: ${error}`,
      'error'
    );

  assert.equal(
    failed('error sending request: client error (Connect): tcp connect error').text,
    'Could not connect to the proxy'
  );
  assert.equal(
    failed('client error (Connect): SOCKS error: connection not allowed').text,
    'The proxy refused to connect to the tracker'
  );
  for (const error of [
    'HTTP status: 407 Proxy Authentication Required',
    'client error (Connect): tunnel error: proxy authorization required',
    'client error (Connect): SOCKS error: credentials not accepted',
  ]) {
    assert.equal(failed(error).text, 'The proxy refused the login', error);
  }
});

test('blames neither side when a request through a proxy times out', () => {
  const line = describe(
    'Initial announce failed, stopping faker: Tracker error: Proxy or tracker timed out: error sending request: operation timed out',
    'error'
  );
  assert.equal(line.text, 'The proxy or the tracker did not answer in time');
});

test('does not mistake words in the tracker address for the cause', () => {
  const refused = describe(
    'Periodic announce failed, will retry next cycle: Tracker error: HTTP error: error sending request for url (https://ssl.t.example/tls/announce): client error (Connect): tcp connect error: Connection refused',
    'error'
  );
  assert.equal(refused.text, 'Could not reach the tracker');
});

test('does not promise a retry when the tracker lost the torrent', () => {
  for (const reason of [
    'Torrent not registered',
    'Torrent removed: rejected at validation',
    'info hash is not authorized with this tracker',
  ]) {
    const issue = describe(
      `Periodic announce failed, stopping faker: Tracker error: Tracker returned error: ${reason}`,
      'warn'
    );
    assert.equal(issue.kind, 'error', reason);
    assert.doesNotMatch(issue.detail, /try again/);
  }
});

test('explains a rejection that arrives when the download finishes', () => {
  const failed = outcome =>
    describe(
      `Completion announce failed, ${outcome}: Tracker error: Tracker returned error: Torrent has been deleted`,
      'error'
    );
  assert.equal(failed('stopping faker').text, 'The tracker does not accept this torrent');
  assert.match(failed('continuing').text, /was not told that the download finished/);
});

test('hides debugging lines but never an unknown problem', () => {
  assert.equal(describe('Announcing to tracker: https://t.example'), null);
  assert.equal(describe('Stopping ratio faker', 'debug'), null);
  assert.equal(
    describe('Stopping faker because tracker issue requires attention: x', 'warn'),
    null
  );
  assert.equal(describe('Request failed: Unknown error', 'error').kind, 'error');
  assert.deepEqual(describe('Disk on fire', 'error'), {
    kind: 'error',
    text: 'Disk on fire',
    source: 'linux',
  });
});

test('does not group torrents that share a name', () => {
  const event = { source: 'a', text: 'Paused' };
  const events = [
    { ...event, instance: '1' },
    { ...event, instance: '2' },
  ];
  assert.equal(groupActivity(events).length, 2);
});

test('groups repeats and puts the newest event first', () => {
  const events = [
    { source: 'a', text: 'Paused', timestamp: 1 },
    { source: 'a', text: 'Report', timestamp: 2 },
    { source: 'a', text: 'Report', timestamp: 3 },
    { source: 'b', text: 'Report', timestamp: 4 },
  ];
  assert.deepEqual(
    groupActivity(events).map(e => [e.source, e.text, e.timestamp, e.count]),
    [
      ['b', 'Report', 4, 1],
      ['a', 'Report', 3, 2],
      ['a', 'Paused', 1, 1],
    ]
  );
});
