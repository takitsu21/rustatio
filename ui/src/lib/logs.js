import { formatBytes } from './core/format.js';

// The backend prefixes messages with "[label] ". The label is an instance id or a torrent
// name, and torrent names can contain brackets themselves.
export function splitSource(message) {
  if (!message.startsWith('[')) return { source: '', text: message };

  let depth = 0;
  for (let i = 0; i < message.length; i++) {
    if (message[i] === '[') depth++;
    else if (message[i] === ']' && --depth === 0) {
      if (message[i + 1] !== ' ') break;
      return { source: message.slice(1, i), text: message.slice(i + 2) };
    }
  }

  // The brackets of the name are not balanced, as in "[[a] b] text"
  const end = message.lastIndexOf('] ');
  if (depth > 0 && end > 0) return { source: message.slice(1, end), text: message.slice(end + 2) };
  return { source: '', text: message };
}

// The torrent a line is about, or '' when it is not known. Some lines only carry the instance id,
// which is looked up in `names`. A name in the line wins: the instance can hold another torrent now.
export function torrentOf({ instance, source }, names) {
  const named = source && source !== instance && source !== `Instance ${instance}`;
  return named ? source : (names.get(instance) ?? '');
}

export function matchesLog(entry, query) {
  const needle = query.trim().toLowerCase();
  const text = `${entry.source} ${entry.text} ${entry.detail ?? ''}`;
  return !needle || text.toLowerCase().includes(needle);
}

export function formatLogLine({ timestamp, level, source, text }) {
  const label = source ? `[${source}] ` : '';
  return `${new Date(timestamp).toISOString()} ${level.toUpperCase()} ${label}${text}`;
}

// Tracker addresses can hold a private passkey, so only their host is kept. Used on everything
// that gets copied, since people paste it in public places.
export function redactSecrets(text) {
  return text
    .replace(/([a-z][a-z\d+.-]*:\/\/)([^\s)"'<>“”]+)/gi, (_, scheme, rest) => {
      const authority = rest.split(/[/?#]/, 1)[0];
      const host = authority.slice(authority.lastIndexOf('@') + 1);
      return `${scheme}${host}${rest.length > authority.length ? '/[hidden]' : ''}`;
    })
    .replace(
      // The value can be quoted, and a cut off answer can miss the closing quote
      /\b(passkey|pass_key|authkey|auth_key|torrent_pass|password|secret|token|key)(\\?["'”]?[ \t]*[=:][ \t]*)(?:\\?"(?:\\.|[^"\\\n])*"?|\\?'(?:\\.|[^'\\\n])*'?|“[^”\n]*”?|[^\s&,;)"'“”]+)/gi,
      '$1$2[hidden]'
    )
    .replace(/\b(bearer )[^\s,;)"']+/gi, '$1[hidden]');
}

const MISSING_TORRENT =
  /torrent not found|not registered|unregistered torrent|unknown torrent|torrent deleted|torrent does not exist|torrent removed|torrent has been (?:removed|deleted)|info hash is not authorized|not authorized for use with this tracker/i;
const RETRY = 'Rustatio will try again on its own.';

// The first match wins, so the precise causes come before the general ones.
const TRACKER_PROBLEMS = [
  [
    /Proxy error: .*(?:407|proxy authorization|user\/pass|authentication|credentials)/i,
    'The proxy refused the login',
    'Check the username and password in the connection settings, or in HTTP_PROXY and HTTPS_PROXY if you use them.',
  ],
  [
    /Proxy error: .*connection not allowed/,
    'The proxy refused to connect to the tracker',
    'Its rules do not allow this address or port.',
  ],
  [
    /Proxy error/,
    'Could not connect to the proxy',
    'Check that it is running, and its address in the connection settings, or in HTTP_PROXY and HTTPS_PROXY if you use them.',
  ],
  [
    /Proxy or tracker timed out/,
    'The proxy or the tracker did not answer in time',
    'Test the proxy in the connection settings. If it works, the tracker may be busy or offline.',
  ],
  [
    /dns error|failed to lookup|name or service not known/i,
    'Could not reach the tracker',
    'Its address was not found. Check your internet connection, VPN or proxy.',
  ],
  [/timed? ?out|deadline/i, 'The tracker did not answer in time', 'It may be busy or offline.'],
  [
    /HTTP status: (401|403)/,
    'The tracker refused access',
    'Your account may not be allowed to use this torrent. Downloading the torrent file again can help.',
  ],
  [
    /HTTP status: (404|410)/,
    'The tracker page was not found',
    'The tracker may have moved. Downloading the torrent file again can help.',
  ],
  [/HTTP status: 429/, 'The tracker asked to slow down', 'It received too many requests.'],
  [/HTTP status: 5\d\d/, 'The tracker is having problems', 'The issue is on its side.'],
  [
    /certificate|tls|ssl/i,
    'Could not connect safely to the tracker',
    'Its security certificate was not accepted.',
  ],
  [/URL parse error/, 'The tracker address is not valid', 'Try another torrent file.'],
  [
    /error sending request|connection|connect\)/i,
    'Could not reach the tracker',
    'It may be offline, or your VPN, proxy or firewall is blocking it.',
  ],
  [
    /Bencode error|Invalid response/,
    'The tracker sent an unreadable answer',
    'It may be having problems.',
  ],
];

function trackerProblem(error) {
  const refusal = error.match(/Tracker returned error: (.+)/)?.[1];
  if (MISSING_TORRENT.test(error)) {
    return {
      kind: 'error',
      text: 'The tracker does not accept this torrent',
      detail:
        'It was probably removed, so it was stopped. Check that it still exists on the tracker website.',
    };
  }
  // A tracker address can contain words such as "ssl", which say nothing about the cause
  const cause = withoutUrls(error);
  const known = !refusal && TRACKER_PROBLEMS.find(([pattern]) => pattern.test(cause));
  const [text, detail] = known
    ? known.slice(1)
    : refusal
      ? ['The tracker refused the request', `Its answer: “${redactSecrets(refusal)}”.`]
      : ['The tracker could not be used', cause];
  return { kind: 'warn', text, detail: `${detail} ${RETRY}` };
}

// Tracker addresses mean little to most people.
function withoutUrls(text) {
  return text.replace(/\s*\(?https?:\/\/[^\s)]+\)?/g, '');
}

function amount(count, noun) {
  return `${count} ${noun}${`${count}` === '1' ? '' : 's'}`;
}

function peers(seeders, leechers) {
  return `${amount(seeders, 'seeder')} and ${amount(leechers, 'leecher')} on this torrent.`;
}

function duration(seconds) {
  const minutes = Math.floor(seconds / 60);
  return minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
}

const HIDDEN = null;

// What a message means for someone who does not know the tracker protocol. The app and the
// backend often report the same step twice, so only one of the two is kept.
const RULES = [
  // Named after the torrent in the message: older servers can put another name in front of it.
  [
    /^Starting ratio faker for torrent: (.+)/s,
    m => ({ kind: 'start', text: 'Started', source: m[1] }),
  ],
  [
    /^Restoring active ratio faker for torrent: (.+)/s,
    m => ({ kind: 'start', text: 'Started again after a restart', source: m[1] }),
  ],
  [
    /^Started successfully\. Seeders: (-?\d+), Leechers: (-?\d+)/,
    m => ({ kind: 'report', text: 'Connected to the tracker', detail: peers(m[1], m[2]) }),
  ],
  [
    /^Periodic announce complete\. Seeders: (-?\d+), Leechers: (-?\d+)/,
    m => ({ kind: 'report', text: 'Sent your stats to the tracker', detail: peers(m[1], m[2]) }),
  ],
  [
    /^(?:Initial|Periodic|Completion) announce failed, (?:will retry (?:on )?next cycle|stopping faker): (.+)/s,
    m => trackerProblem(m[1]),
  ],
  [
    /^Stop announce failed/,
    () => ({
      kind: 'warn',
      text: 'The tracker was not told that this torrent stopped',
      detail: 'Nothing to do, it will notice on its own.',
    }),
  ],
  [
    /^Completion announce failed/,
    () => ({
      kind: 'warn',
      text: 'The tracker was not told that the download finished',
      detail: 'Your stats are still sent as usual.',
    }),
  ],
  [
    /^Scrape failed/,
    () => ({
      kind: 'warn',
      text: 'Could not refresh the seeder and leecher counts',
      detail: `Your stats are not affected. ${RETRY}`,
    }),
  ],
  [
    /^Tracker warning: (.+)/s,
    m => ({ kind: 'warn', text: 'Message from the tracker', detail: withoutUrls(m[1]) }),
  ],
  [/^Stopping ratio faker$/, () => ({ kind: 'stop', text: 'Stopped' })],
  [/^Pausing ratio faker$/, () => ({ kind: 'pause', text: 'Paused' })],
  [/^Resuming ratio faker$/, () => ({ kind: 'start', text: 'Resumed' })],
  [
    /^Target ratio reached: \S+ >= (\S+)/,
    m => ({ kind: 'goal', text: 'Ratio goal reached', detail: `Goal: ${Number(m[1])}.` }),
  ],
  [
    /^Target uploaded reached: \d+ >= (\d+)/,
    m => ({
      kind: 'goal',
      text: 'Upload goal reached',
      detail: `Goal: ${formatBytes(Number(m[1]), 2)}.`,
    }),
  ],
  [
    /^Target downloaded reached: \d+ >= (\d+)/,
    m => ({
      kind: 'goal',
      text: 'Download goal reached',
      detail: `Goal: ${formatBytes(Number(m[1]), 2)}.`,
    }),
  ],
  [
    /^Target seed time reached: \d+s >= (\d+)s/,
    m => ({ kind: 'goal', text: 'Seed time goal reached', detail: `Goal: ${duration(m[1])}.` }),
  ],
  [
    /^Stop condition met, idling/,
    () => ({
      kind: 'pause',
      text: 'Uploading ended because your stop rule was met',
      detail: 'The torrent stays connected to the tracker.',
    }),
  ],
  [
    /^Stop condition met, stopping/,
    () => ({ kind: 'goal', text: 'Stopping because your stop rule was met' }),
  ],
  [
    /^(?:Torrent loaded|Loaded torrent): (.+) \([^()]*\)$/,
    m => ({ kind: 'info', text: 'Torrent loaded', source: m[1] }),
  ],
  [
    /^Failed to load torrent: (.+)/s,
    m => ({ kind: 'error', text: 'The torrent file could not be opened', detail: m[1] }),
  ],
  [/^Imported (\d+) torrent/, m => ({ kind: 'info', text: `${amount(m[1], 'torrent')} added` })],
  [
    /^Detected new VPN forwarded port (\d+)/,
    m => ({ kind: 'info', text: 'Your VPN changed its port', detail: `Now using port ${m[1]}.` }),
  ],
  [
    /^Failed to bind peer listener on port (\d+)/,
    m => ({
      kind: 'warn',
      text: `Port ${m[1]} could not be opened`,
      detail: 'Another app may be using it. Pick another port in the configuration.',
    }),
  ],
  [
    /^(?:Scheduler: )?[Ff]ailed to save state/,
    () => ({
      kind: 'error',
      text: 'Your progress could not be saved',
      detail: 'Check the free space and the permissions of the data folder.',
    }),
  ],
  [
    /^(?:Request failed|Failed to start faker|Auto-start failed): (.+)/s,
    m => ({ kind: 'error', text: 'That did not work', detail: withoutUrls(m[1]) }),
  ],
  // A warning that is always followed by a failed announce, logged as an error. Only hide lines
  // whose replacement is at least as severe, or nothing is left when the log level keeps less.
  [/^Stopping faker because tracker issue/, () => HIDDEN],
];

// Turns a log line into { kind, text, detail }, or null when it only matters for debugging.
export function describeLog({ level, source, text }) {
  if (level === 'debug' || level === 'trace') return HIDDEN;
  for (const [pattern, describe] of RULES) {
    const match = text.match(pattern);
    if (match) return describe(match);
  }
  if (level === 'error' || level === 'warn') {
    return { kind: level, text: withoutUrls(text), source };
  }
  return HIDDEN;
}

export function isProblem({ kind }) {
  return kind === 'error' || kind === 'warn';
}

// Newest first, with repeats of the same event counted on one line.
export function groupActivity(events) {
  const groups = [];
  for (let i = events.length - 1; i >= 0; i--) {
    const event = events[i];
    const last = groups.at(-1);
    if (last && ['instance', 'source', 'text', 'detail'].every(key => last[key] === event[key])) {
      last.count++;
    } else {
      groups.push({ ...event, count: 1 });
    }
  }
  return groups;
}
