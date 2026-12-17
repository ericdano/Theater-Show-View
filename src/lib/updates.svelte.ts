// App updates. macOS: Sparkle shows its own windows; this only opens its
// "Check for Updates" window. Windows: the Rust side checks the GitHub
// release feed (hourly, unless turned off) and this module offers the update
// and shows the download.

import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

export interface Available {
  version: string;
  notes: string;
}

export const updates = $state({
  /** A newer version on offer (Windows). */
  available: null as Available | null,
  /** The offer was put aside with "Later"; Settings still shows it. */
  dismissed: false,
  checking: false,
  /** Result of the last check run from Settings. */
  checked: '' as string,
  installing: false,
  done: 0,
  total: 0 as number | null,
  error: '',
});

let listening = false;

export async function listenForUpdates() {
  if (listening) return;
  listening = true;
  await Promise.all([
    listen<Available>('update-available', (e) => {
      updates.available = e.payload;
      updates.dismissed = false;
    }),
    listen<{ done: number; total: number | null }>('update-progress', (e) => {
      updates.done = e.payload.done;
      updates.total = e.payload.total;
    }),
  ]);
}

/** Check now (from Settings). On macOS (`sparkle`) this opens Sparkle's window, which reports the result. */
export async function checkForUpdates(sparkle = false) {
  updates.checking = true;
  updates.checked = '';
  updates.error = '';
  try {
    const found = await invoke<Available | null>('check_for_updates');
    if (sparkle) return;
    updates.available = found;
    updates.dismissed = false;
    updates.checked = found ? '' : 'Theater Show View is up to date.';
  } catch (e) {
    updates.error = String(e);
  } finally {
    updates.checking = false;
  }
}

/** Windows: download and run the installer; the app closes and restarts. */
export async function installUpdate() {
  updates.installing = true;
  updates.error = '';
  updates.done = 0;
  updates.total = null;
  try {
    await invoke('install_update');
  } catch (e) {
    updates.error = String(e);
    updates.installing = false;
  }
}
