// EventSource replacement for remote servers: the native one can neither send
// an Authorization header nor go through the desktop app's Rust HTTP client.

/** Incremental text/event-stream parser. Calls onEvent(name, data) per event. */
export function createEventParser(onEvent) {
  let buffer = '';
  let name = '';
  let data = [];

  return chunk => {
    buffer += chunk;
    const lines = buffer.split('\n');
    buffer = lines.pop();

    for (const raw of lines) {
      const line = raw.endsWith('\r') ? raw.slice(0, -1) : raw;
      if (line === '') {
        if (data.length > 0) onEvent(name || 'message', data.join('\n'));
        name = '';
        data = [];
        continue;
      }
      const colon = line.indexOf(':');
      const field = colon === -1 ? line : line.slice(0, colon);
      const value = colon === -1 ? '' : line.slice(colon + 1).replace(/^ /, '');
      if (field === 'event') name = value;
      else if (field === 'data') data.push(value);
    }
  };
}

/**
 * Build an EventSource-like class over `fetcher`, reconnecting until closed.
 * The server sends a keep-alive every 15 seconds, so a longer silence means
 * the connection died without being closed (e.g. the computer slept).
 */
export function createFetchEventSource(
  fetcher,
  { headers = {}, onStatus = () => {}, retryMs = 3000, silenceMs = 45000 } = {}
) {
  return class FetchEventSource {
    #handlers = new Map();
    #closed = false;
    #abort = null;
    #retry = null;
    #watchdog = null;
    onerror = null;

    constructor(url) {
      this.url = url;
      this.#connect();
    }

    addEventListener(name, handler) {
      this.#handlers.set(name, [...(this.#handlers.get(name) ?? []), handler]);
    }

    close() {
      this.#closed = true;
      clearTimeout(this.#retry);
      clearTimeout(this.#watchdog);
      this.#abort?.abort();
    }

    async #connect() {
      const abort = new AbortController();
      this.#abort = abort;
      const alive = () => {
        clearTimeout(this.#watchdog);
        this.#watchdog = setTimeout(() => abort.abort(), silenceMs);
      };

      try {
        alive();
        const response = await fetcher(this.url, {
          headers: { Accept: 'text/event-stream', ...headers },
          signal: abort.signal,
        });
        if (!response.ok) throw new Error(`HTTP ${response.status}`);
        if (this.#closed) return;
        onStatus(true);

        const parse = createEventParser((name, data) => {
          if (this.#closed) return;
          for (const handler of this.#handlers.get(name) ?? []) handler({ data });
        });
        const decoder = new TextDecoder();
        const reader = response.body.getReader();
        for (;;) {
          const { done, value } = await reader.read();
          if (this.#closed) return;
          if (done) throw new Error('The server closed the connection');
          alive();
          parse(decoder.decode(value, { stream: true }));
        }
      } catch (error) {
        if (this.#closed) return;
        onStatus(false);
        this.onerror?.(error);
        this.#retry = setTimeout(() => this.#connect(), retryMs);
      } finally {
        clearTimeout(this.#watchdog);
      }
    }
  };
}
