// TV screens (kiosks): the app's pages opened in a browser, served by a
// Theater Show View server. Instead of going through the app's Rust side, the
// page talks to the server's WebSocket itself, with the same protocol as the
// apps (see crates/core/src/server.rs), and only ever watches.

import { ENGINE_EVENTS, app, applyState, setRpc, type EngineState } from './store.svelte';

/** What the address asks for: `?board=Backstage%20TV&passcode=crew&name=Stage%20left%20TV`. */
export interface KioskParams {
  board: string;
  passcode: string;
  name: string;
}

export function kioskParams(search = location.search): KioskParams {
  const q = new URLSearchParams(search);
  const board = (q.get('board') ?? '').trim();
  return {
    board,
    passcode: q.get('passcode') ?? q.get('code') ?? '',
    name: (q.get('name') ?? '').trim() || (board ? `TV: ${board}` : 'TV screen'),
  };
}

const REQUEST_TIMEOUT = 15000;

/** Connect to the server that served this page, and keep reconnecting for as long as the page is open. */
export function connectKiosk(params: KioskParams) {
  app.kiosk = { live: false, error: '' };
  const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
  const url = `${proto}//${location.host}/ws`;
  let socket: WebSocket | null = null;
  let attempt = 0;
  let nextId = 1;
  const pending = new Map<number, { resolve: (v: unknown) => void; reject: (e: unknown) => void; timer: number }>();

  setRpc((req) => {
    const ws = socket;
    if (!ws || ws.readyState !== WebSocket.OPEN || !app.kiosk?.live) return Promise.reject('Not connected to the server.');
    const id = nextId++;
    return new Promise((resolve, reject) => {
      const timer = window.setTimeout(() => {
        pending.delete(id);
        reject('The server did not answer.');
      }, REQUEST_TIMEOUT);
      pending.set(id, { resolve, reject, timer });
      ws.send(JSON.stringify({ type: 'request', id, req }));
    });
  });

  function failAll(why: string) {
    for (const [, p] of pending) {
      clearTimeout(p.timer);
      p.reject(why);
    }
    pending.clear();
  }

  function open() {
    const ws = new WebSocket(url);
    socket = ws;
    ws.onopen = () => ws.send(JSON.stringify({ type: 'hello', passcode: params.passcode, client: params.name }));
    ws.onmessage = (e) => {
      let m: Record<string, unknown>;
      try {
        m = JSON.parse(String(e.data));
      } catch {
        return;
      }
      switch (m.type) {
        case 'welcome':
          attempt = 0;
          applyState(m.state as EngineState);
          app.kiosk = { live: true, error: '' };
          break;
        case 'event':
          ENGINE_EVENTS[m.event as string]?.(m.payload);
          break;
        case 'resync':
          applyState(m.state as EngineState);
          break;
        case 'response': {
          const p = pending.get(m.id as number);
          if (!p) break;
          pending.delete(m.id as number);
          clearTimeout(p.timer);
          if (m.ok) p.resolve(m.result);
          else p.reject(m.error);
          break;
        }
        case 'error':
          if (app.kiosk) app.kiosk.error = m.message === 'wrong passcode' ? WRONG_PASSCODE : String(m.message ?? 'The server refused this screen.');
          break;
      }
    };
    ws.onclose = () => {
      if (socket !== ws) return;
      socket = null;
      failAll('Lost the connection to the server.');
      if (app.kiosk) {
        const refused = app.kiosk.error;
        app.kiosk = { live: false, error: refused || 'Lost the connection to the server. Trying again…' };
      }
      // Back off to 10 s; keep trying for ever, since nobody is there to press anything.
      attempt++;
      setTimeout(open, Math.min(10000, 500 * 2 ** Math.min(attempt, 5)));
    };
  }
  open();
}

const WRONG_PASSCODE =
  'The server needs a passcode for watching. Add it to this screen’s address: …&passcode=<the view passcode>';
