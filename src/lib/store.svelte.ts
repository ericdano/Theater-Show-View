// App state mirrored from the Rust backend. The backend pushes events; this
// module applies them to reactive state that the components read.

import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { UserAttentionType, getCurrentWindow } from '@tauri-apps/api/window';
import { ask, message, open, save } from '@tauri-apps/plugin-dialog';
import type {
  Crew,
  ActiveNote, AppStatus, AudioInput, AudioInputs, AudioSource, Camera, CueRow, Device, DeviceConfig, DeviceKind, Found, Note, RemoteStatus, Scope, ServerBoard, Settings,
  ShowInfo, Script, CueMark, ScriptLive, ScriptState, UsbCameras, UsbSource, Intercom, TalkState, TalkMessage,
} from './types';

/** The crews a show starts with (the engine's defaults, for before it answers). */
export const DEFAULT_CREWS: Crew[] = ['#4aa3ff', '#f0a03c', '#5cc46a', '#d070d0'].map((colour, i) => ({
  letter: 'ABCD'[i],
  name: '',
  colour,
}));

export const app = $state({
  devices: {} as Record<string, Device>,
  /** RTSP and USB cameras, in the order they were added. */
  cameras: [] as Camera[],
  /** Audio sources (booth feeds) on the computer running the show. */
  audio: [] as AudioSource[],
  /** The computer running the show can capture audio (Mac and Windows). */
  audioSupported: false,
  /** Stage view boards saved on the server for TV screens, by name. */
  boards: [] as ServerBoard[],
  /** Talk's server (the intercom) on the computer running the show; null from older servers. */
  intercom: null as Intercom | null,
  /** This app's own talk connection. */
  talk: { state: 'off' } as TalkState,
  /** Text messages on talk, newest last. */
  talkMessages: [] as TalkMessage[],
  /** A call light from someone on talk, flashing until dismissed. */
  callLight: null as { sender: string; at: number } | null,
  /** The show's script (null: none imported yet) and its cue marks. */
  script: null as Script | null,
  marks: [] as CueMark[],
  /** The show's Deck Crews (A, B…: name and colour). */
  crews: DEFAULT_CREWS as Crew[],
  scriptLive: { current: null, firedAt: 0, standby: {} } as ScriptLive,
  /** The script is shown in the main area instead of a device. */
  scriptOpen: false,
  /** A camera or talk shown in the middle of the window, in place of a device. */
  panel: null as { kind: 'camera'; id: string } | { kind: 'talk' } | null,
  /** The import review (or corrections) screen, when open. */
  scriptReview: null as { script: Script; mode: 'import' | 'edit' } | null,
  /** The open show; null when not connected, or from a server older than show files. */
  show: null as ShowInfo | null,
  /**
   * Set when running in a browser as a TV screen (kiosk) instead of in the
   * app: whether the server connection is up, and why not.
   */
  kiosk: null as { live: boolean; error: string } | null,
  notes: [] as Note[],
  active: {} as Record<string, ActiveNote>,
  found: [] as Found[],
  scanning: false,
  selectedId: null as string | null,
  /** Per-device UI choice of workspace (QLab) and cue list. */
  view: {} as Record<string, { workspace?: string; list?: string }>,
  stageMode: false,
  /** Note open in the editor (a fresh one has an empty id). */
  editing: null as Note | null,
  error: '' as string,
  /** Mode, sharing and server connection, from the Rust side. */
  status: null as AppStatus | null,
  settingsOpen: false,
  /** The "Load notes from CSV" window. */
  csvImportOpen: false,
  /** Bumped whenever an app connects to or leaves this server (server mode). */
  serverClientsChanged: 0,
  /** Device whose settings form is open. */
  editingDeviceId: null as string | null,
});

/** Whether this app may change devices and notes (false for view-only server clients). */
export function canEdit() {
  return app.status?.role !== 'view';
}

export interface EngineState {
  devices: Device[];
  notes: { notes: Note[]; active: Record<string, ActiveNote> };
  discovery: { found: Found[]; scanning: boolean };
  /** Absent from servers older than camera support. */
  cameras?: Camera[];
  /** Absent from servers older than TV screens. */
  boards?: ServerBoard[];
  /** Absent from servers older than audio sources. */
  audio?: { supported: boolean; sources: AudioSource[] };
  /** Absent from servers older than show files. */
  show?: ShowInfo;
  /** Absent from servers older than scripts. */
  script?: ScriptState;
  /** Absent from servers older than talk (2.7). */
  intercom?: Intercom;
}

export function applyState(s: EngineState) {
  app.intercom = s.intercom ?? null;
  app.cameras = s.cameras ?? [];
  app.audio = s.audio?.sources ?? [];
  app.audioSupported = s.audio?.supported ?? false;
  app.boards = s.boards ?? [];
  app.show = s.show ?? null;
  app.script = s.script?.script ?? null;
  app.marks = s.script?.marks ?? [];
  app.crews = s.script?.crews?.length ? s.script.crews : DEFAULT_CREWS;
  app.scriptLive = s.script?.live ?? { current: null, firedAt: 0, standby: {} };
  checkFollower();
  const devices: Record<string, Device> = {};
  for (const d of s.devices) devices[d.config.id] = d;
  app.devices = devices;
  app.notes = s.notes.notes;
  app.active = s.notes.active;
  app.found = s.discovery.found;
  app.scanning = s.discovery.scanning;
  if (!app.selectedId || !app.devices[app.selectedId]) {
    const saved = localStorage.getItem('selected');
    app.selectedId = saved && app.devices[saved] ? saved : (s.devices[0]?.config.id ?? null);
  }
}

export async function refreshStatus() {
  app.status = await invoke<AppStatus>('get_status');
}

/** What each engine event changes, whether it comes from the app or (TV screens) straight from a server. */
export const ENGINE_EVENTS: Record<string, (p: any) => void> = {
  'device-status': (p: { id: string; status: Device['status'] }) => {
    const d = app.devices[p.id];
    if (d) d.status = p.status;
  },
  'device-structure': (p: { id: string; structure: Device['structure'] }) => {
    const d = app.devices[p.id];
    if (d) d.structure = p.structure;
  },
  'device-live': (p: { id: string; live: Device['live'] }) => {
    const d = app.devices[p.id];
    if (d) d.live = p.live;
  },
  'device-name': (p: { id: string; defaultName: string }) => {
    const d = app.devices[p.id];
    if (d) d.defaultName = p.defaultName;
  },
  // Added or changed on the server after this app connected.
  'device-added': (p: { device: Device }) => {
    if (!app.devices[p.device.config.id]) app.devices[p.device.config.id] = p.device;
  },
  'device-config': (p: { config: DeviceConfig }) => {
    const d = app.devices[p.config.id];
    if (d) d.config = p.config;
  },
  'device-removed': (p: { id: string }) => {
    delete app.devices[p.id];
    if (app.selectedId === p.id) app.selectedId = Object.keys(app.devices)[0] ?? null;
  },
  discovery: (p: { found: Found[]; scanning: boolean }) => {
    app.found = p.found;
    app.scanning = p.scanning;
  },
  'notes-changed': (p: { notes: Note[] }) => (app.notes = p.notes),
  'notes-active': (p: { active: Record<string, ActiveNote> }) => (app.active = p.active),
  cameras: (p: { cameras: Camera[] }) => (app.cameras = p.cameras),
  'audio-sources': (p: { sources: AudioSource[] }) => (app.audio = p.sources),
  'audio-level': (p: { id: string; db: number }) => (audioLevels[p.id] = { db: p.db, at: Date.now() }),
  boards: (p: { boards: ServerBoard[] }) => (app.boards = p.boards),
  intercom: (p: Intercom) => {
    app.intercom = p;
  },
  // This app's own talk connection (never from a server).
  talk: (p: TalkState) => {
    app.talk = p;
  },
  'talk-call': (p: { sender: string }) => {
    app.callLight = { sender: p.sender, at: Date.now() };
    try {
      void getCurrentWindow().requestUserAttention(UserAttentionType.Critical).catch(() => {});
    } catch {
      // Not in the app (a browser).
    }
  },
  'talk-chat': (p: Omit<TalkMessage, 'at'>) => {
    app.talkMessages = [...app.talkMessages.slice(-49), { ...p, at: Date.now() }];
  },
  show: (p: ShowInfo) => {
    app.show = p;
  },
  script: (p: { script: Script | null; marks: CueMark[]; crews?: Crew[] }) => {
    app.script = p.script;
    app.marks = p.marks;
    if (p.crews?.length) app.crews = p.crews;
  },
  'script-crews': (p: { crews: Crew[] }) => {
    app.crews = p.crews;
  },
  'script-marks': (p: { marks: CueMark[] }) => {
    app.marks = p.marks;
  },
  'script-live': (p: { live: ScriptLive }) => {
    serverLine = p.live.line ?? null;
    app.scriptLive = p.live;
    // Key presses still on their way: news of an earlier one mustn't move the line back.
    if (linesInFlight > 0) app.scriptLive.line = wantedLine;
    checkFollower();
  },
  // Full state after switching mode or (re)connecting to a server.
  resync: (p: EngineState) => applyState(p),
};

let started = false;

export async function start() {
  if (started) return;
  started = true;
  await Promise.all([
    ...Object.entries(ENGINE_EVENTS).map(([name, apply]) => listen<unknown>(name, (e) => apply(e.payload))),
    listen<AppStatus>('app-status', (e) => (app.status = e.payload)),
    listen<RemoteStatus>('remote-status', (e) => {
      if (app.status) {
        app.status.remote = e.payload;
        if (e.payload.role) app.status.role = e.payload.role;
      }
    }),
    listen<{ count: number }>('server-clients', (e) => {
      if (app.status?.share) app.status.share.clients = e.payload.count;
      app.serverClientsChanged++;
    }),
  ]);
  await refreshStatus();
  const s = await call<EngineState>('get_state');
  if (s) applyState(s);
  if (app.status?.globalKeys && talkGlobalKey.key) void setTalkGlobalKey(talkGlobalKey.key);
}

/** Sends a request to the engine: through the app, or (TV screens) straight to the server. */
type Rpc = (req: Record<string, unknown>) => Promise<unknown>;
let rpc: Rpc = (req) => invoke('call', { req });
export function setRpc(f: Rpc) {
  rpc = f;
}

/** Every request goes through one command, answered locally or by the server. */
async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T | undefined> {
  try {
    app.error = '';
    return (await rpc({ cmd, ...args })) as T;
  } catch (e) {
    app.error = String(e);
    return undefined;
  }
}

export function select(id: string) {
  app.selectedId = id;
  app.scriptOpen = false;
  app.panel = null;
  localStorage.setItem('selected', id);
}

/** Show a camera, or talk, in the middle of the window. */
export function openPanel(p: { kind: 'camera'; id: string } | { kind: 'talk' }) {
  app.panel = p;
  app.scriptOpen = false;
}

export async function addDevice(kind: DeviceKind, host: string, port?: number, name?: string, group?: string) {
  const d = await call<Device>('add_device', { kind, host, port: port || null, name: name || null, group: group || null });
  if (d) {
    // The device-added event may have come first, with newer status.
    app.devices[d.config.id] ??= d;
    select(d.config.id);
  }
}

export const updateDevice = (config: DeviceConfig) => call('update_device', { config });
export const removeDevice = (id: string) => call('remove_device', { id });

/** Ask, then remove a device. Its notes are kept. */
export async function confirmRemoveDevice(d: Device) {
  if (await confirmAction(`Remove ${displayName(d)} from Theater Show View? Its Deck Crew notes are kept.`, 'Remove')) {
    if (app.editingDeviceId === d.config.id) app.editingDeviceId = null;
    await removeDevice(d.config.id);
  }
}

/** Open a device's settings form (selecting it first). */
export function editDevice(id: string) {
  select(id);
  app.editingDeviceId = app.editingDeviceId === id ? null : id;
}

/** Group names in use, sorted. */
export function deviceGroups(): string[] {
  return [...new Set(Object.values(app.devices).map((d) => d.config.group?.trim() || '').filter(Boolean))].sort((a, b) =>
    a.localeCompare(b),
  );
}

// Discovered devices the user chose to hide from "On the network", kept on this device.
const HIDDEN_KEY = 'cueview.hiddenFound';
export const hiddenFound = $state<string[]>(JSON.parse(localStorage.getItem(HIDDEN_KEY) ?? '[]'));
export const foundKey = (f: { kind: string; host: string; port: number }) => `${f.kind}@${f.host}:${f.port}`;
export function hideFound(key: string, hide = true) {
  const i = hiddenFound.indexOf(key);
  if (hide && i < 0) hiddenFound.push(key);
  if (!hide && i >= 0) hiddenFound.splice(i, 1);
  localStorage.setItem(HIDDEN_KEY, JSON.stringify(hiddenFound));
}

/** A hint when a connection error looks like macOS's Local Network privacy block. */
export function networkHint(detail: string | undefined): string {
  if (!detail) return '';
  if (/no route to host|os error 65|EHOSTUNREACH/i.test(detail) && /Mac/i.test(navigator.userAgent))
    return 'macOS may be blocking Theater Show View from the local network. Turn it on in System Settings › Privacy & Security › Local Network, then quit and reopen Theater Show View.';
  return '';
}
export const reconnectDevice = (id: string) => call('reconnect_device', { id });
export const setField = (id: string, key: string, value: string) =>
  call('set_device_field', { id, key, value });
export const rescan = () => call('rescan');

export async function saveNote(note: Note) {
  return call<Note>('save_note', { note });
}
export const deleteNote = (id: string) => call('delete_note', { id });

export interface ImportResult {
  imported: number;
  byNumber: number;
  unmatched: string[];
  skipped: number;
  removed: number;
}

/** Load notes into a show, matching each to a cue by id, then by cue number. */
export const importNotesRequest = (notes: Note[], scope: Scope, replace: boolean) =>
  call<ImportResult>('import_notes', { notes, scope: scope.id, scopeName: scope.name, replace });
export const activateNote = (scope: string, noteId: string | null) =>
  call('activate_note', { scope, noteId });

/** An RTSP camera, or a USB camera on the computer running the show when `usb` is given. */
export async function addCamera(name: string, url: string, username: string, password: string, usb: UsbSource | null = null) {
  return call<Camera>('add_camera', { name, url, username, password, usb });
}
/** `password` null keeps the saved one. */
export const updateCamera = (id: string, name: string, url: string, username: string, password: string | null, usb: UsbSource | null = null) =>
  call('update_camera', { id, name, url, username, password, usb });

/** The USB cameras plugged into the computer running the show. */
export const listUsbCameras = () => call<UsbCameras>('list_usb_cameras');

export async function confirmRemoveCamera(c: Camera) {
  if (await confirmAction(`Remove the camera ${cameraName(c)}? Anyone watching it loses the picture.`, 'Remove')) {
    await call('remove_camera', { id: c.id });
  }
}

/** Input levels of audio sources while they capture (dBFS, -60 = silence), for meters. */
export const audioLevels = $state<Record<string, { db: number; at: number }>>({});

export const listAudioInputs = () => call<AudioInputs>('list_audio_inputs');
export interface TalkEdit {
  host: string;
  port: number;
  channel: string;
  /** null keeps the saved password. */
  password: string | null;
}
export const addAudioSource = (name: string, input: AudioInput, bitrate: number, talk: TalkEdit | null) =>
  call<AudioSource>('add_audio_source', { name, input, bitrate, talk });
export const updateAudioSource = (id: string, name: string, input: AudioInput, bitrate: number, talk: TalkEdit | null) =>
  call('update_audio_source', { id, name, input, bitrate, talk });
export async function confirmRemoveAudioSource(a: AudioSource) {
  if (await confirmAction(`Remove the audio source ${a.name}? Anyone listening loses the sound.`, 'Remove')) {
    await call('remove_audio_source', { id: a.id });
  }
}
/** Hear an audio source with a camera ('' = none). */
export const setCameraAudio = (id: string, audio: string) => call('set_camera_audio', { id, audio });
/** Ask the server (or this app) to send an audio source: WebRTC offer in, answer out. Throws on failure. */
export const listenAudio = (id: string, offer: string) =>
  rpc({ cmd: 'listen_audio', id, offer }) as Promise<{ session: string; answer: string }>;

export const cameraName = (c: Camera) => c.name || c.usb?.deviceName || c.url.replace(/^rtsp:\/\//, '');

/** Ask the server (or this app) to send a camera's video: WebRTC offer in, answer out. Throws on failure. */
export const watchCamera = (id: string, offer: string) =>
  rpc({ cmd: 'watch_camera', id, offer }) as Promise<{ session: string; answer: string }>;
export const stopWatching = (session: string) => rpc({ cmd: 'stop_watching', session }).catch(() => {});

/** Save a Stage view board on the server (or this app) for TV screens. */
export const saveServerBoard = (name: string, layout: unknown) => call<ServerBoard>('save_board', { name, layout });
export const removeServerBoard = (name: string) => call('remove_board', { name });

export function displayName(d: Device) {
  return d.config.name || d.defaultName || d.config.host;
}

export const KIND_LABELS: Record<DeviceKind, string> = { qlab: 'QLab', eos: 'ETC Eos', theatremix: 'TheatreMix', music: 'Music' };

/** Devices with cues (all but Music, which only shows what's playing). */
export const cueDevices = () => Object.values(app.devices).filter((d) => d.config.kind !== 'music');
export const kindLabel = (k: DeviceKind) => KIND_LABELS[k] ?? k;

/** TheatreMix colour names → swatch colours (matching QLab's). */
export const CUE_COLOURS: Record<string, string> = {
  red: '#a8322b', orange: '#b8651a', yellow: '#b09a17', green: '#3c8a2e', blue: '#2a5fa8', purple: '#6e3ba0',
};

/** All cue scopes of a device: QLab workspaces, or the one Eos / TheatreMix show. */
export function scopesOf(d: Device | undefined): Scope[] {
  const s = d?.structure;
  if (!s) return [];
  if (s.kind === 'qlab') return s.workspaces.map((w) => ({ id: w.id, name: w.name, lists: w.lists }));
  return [{ id: s.scope, name: s.show || kindLabel(s.kind), lists: s.lists }];
}

/** The scope currently shown for a device. */
export function currentScope(d: Device | undefined): Scope | undefined {
  if (!d) return undefined;
  const scopes = scopesOf(d);
  const want = app.view[d.config.id]?.workspace;
  return scopes.find((s) => s.id === want) ?? scopes[0];
}

/** Cue ids that are on standby (playhead / pending) in a scope. */
export function standbyIds(d: Device, scope: string): string[] {
  const s = d.structure;
  if (!s || !d.live) return [];
  if (s.kind === 'qlab') {
    const ws = (d.live as import('./types').QlabLive).workspaces?.[scope];
    return ws ? (Object.values(ws.playheads).filter(Boolean) as string[]) : [];
  }
  if (s.kind === 'theatremix') return []; // TheatreMix doesn't report what's next
  const p = (d.live as import('./types').EosLive).pending;
  return p ? [p] : [];
}

/** Notes for a scope, ordered as their cues appear in the cue lists. */
export function notesFor(scope: Scope): Note[] {
  const order = new Map<string, number>();
  let i = 0;
  for (const l of scope.lists) for (const c of l.cues) order.set(c.id, i++);
  const notes = app.notes.filter((n) => n.scope === scope.id);
  // TheatreMix only knows cues that have fired: order its notes by cue number.
  if (scope.id.startsWith('tmix:')) return notes.sort((a, b) => cueNum(a.cueNumber) - cueNum(b.cueNumber));
  // Notes on one cue: untimed first, then by time into the cue.
  return notes.sort((a, b) => (order.get(a.cueId) ?? 1e9) - (order.get(b.cueId) ?? 1e9) || (a.at ?? 0) - (b.at ?? 0));
}

/** Timed notes are for QLab, the one device that reports how far into a cue it is. */
export const scopeHasTimes = (scopeId: string) =>
  !scopeId.startsWith('eos:') && !scopeId.startsWith('tmix:') && scopeId !== 'script';

export { formatCueTime, parseCueTime } from './cueTime';
import { formatCueTime } from './cueTime';
import { layout } from './layout.svelte';

/** "Cue 5", or "Cue 5 · 1:23 in" for a timed note. */
export const noteCue = (n: Note) =>
  n.scope === 'script'
    ? `D${crewOf(app.marks.find((m) => m.deviceKind === 'crew' && m.cueId === n.cueId)?.crew).letter} ${n.cueNumber || n.cueName || '?'}`
    : `Cue ${n.cueNumber || '?'}${n.at ? ` · ${formatCueTime(n.at)} in` : ''}`;

const cueNum = (n: string) => {
  const v = parseFloat(n);
  return Number.isNaN(v) ? 1e9 : v;
};

/** "12s ago", "3m ago", "1h 5m ago". */
export function ago(ms: number, now = Date.now()): string {
  const s = Math.max(0, Math.round((now - ms) / 1000));
  if (s < 60) return `${s}s ago`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m}m ago`;
  return `${Math.floor(m / 60)}h ${m % 60}m ago`;
}

/** QLab's time format: `mm:ss.cc`, with hours (`h:mm:ss.cc`) from one hour up. */
export function formatQlabTime(secs: number | undefined | null): string {
  if (secs == null || secs < 0 || Number.isNaN(secs)) return '';
  const cs = Math.round(secs * 100); // whole hundredths, so 59.999 shows as 01:00.00
  const h = Math.floor(cs / 360000);
  const m = Math.floor(cs / 6000) % 60;
  const s = Math.floor(cs / 100) % 60;
  const c = cs % 100;
  const p2 = (n: number) => String(n).padStart(2, '0');
  return `${h ? `${h}:` : ''}${p2(m)}:${p2(s)}.${p2(c)}`;
}

export function formatTime(secs: number | undefined | null): string {
  if (secs == null || secs < 0 || Number.isNaN(secs)) return '';
  const m = Math.floor(secs / 60);
  const s = secs - m * 60;
  return `${m}:${s.toFixed(1).padStart(4, '0')}`;
}

/** Open the editor on the note for this cue, or a new note bound to it. */
export function editNoteForCue(scope: Scope, cue: CueRow) {
  const onCue = app.notes.filter((n) => n.scope === scope.id && n.cueId === cue.id);
  const existing = onCue.find((n) => !n.at) ?? onCue[0];
  app.editing = existing
    ? { ...existing }
    : {
        id: '',
        scope: scope.id,
        scopeName: scope.name,
        cueId: cue.id,
        cueNumber: cue.number,
        cueName: cue.name,
        trigger: 'go',
        title: '',
        body: '',
        updatedAt: 0,
      };
}

const BEFORE_DEMO_KEY = 'cueview.beforeDemo';

export async function saveSettings(settings: Settings) {
  try {
    app.error = '';
    const was = app.status?.settings.mode;
    if (settings.mode === 'demo' && was && was !== 'demo') localStorage.setItem(BEFORE_DEMO_KEY, was);
    app.status = await invoke<AppStatus>('save_settings', { settings });
    return true;
  } catch (e) {
    app.error = String(e);
    return false;
  }
}

/** Run the built-in demo show (simulated QLab and Eos, nothing saved). */
export async function startDemo() {
  if (app.status) await saveSettings({ ...$state.snapshot(app.status.settings), mode: 'demo' });
}

/** Back to the mode used before the demo (iOS: connecting to a server). */
export async function leaveDemo() {
  if (!app.status) return;
  const before = localStorage.getItem(BEFORE_DEMO_KEY);
  const mode = before === 'standalone' && !app.status.clientOnly ? 'standalone' : 'client';
  await saveSettings({ ...$state.snapshot(app.status.settings), mode });
}

/** Disconnect from a device (it stays in the list) or connect again. */
export const setDeviceEnabled = (d: Device, enabled: boolean) => updateDevice({ ...d.config, enabled });

export const confirmAction = (text: string, okLabel = 'OK') =>
  ask(text, { title: 'Theater Show View', kind: 'warning', okLabel, cancelLabel: 'Cancel' });

const NOTES_FILTER = [{ name: 'Theater Show View notes', extensions: ['cuenotes'] }];

/** Save a show's Deck Crew notes to a .cuenotes file. */
export async function exportNotes(scope: Scope) {
  const path = await save({
    title: 'Save Deck Crew notes',
    defaultPath: `${scope.name || 'Show'} notes.cuenotes`,
    filters: NOTES_FILTER,
  });
  if (!path) return;
  try {
    const n = await invoke<number>('export_notes', { path, scope: scope.id, show: scope.name });
    await message(`Saved ${n} note${n === 1 ? '' : 's'}.`, { title: 'Theater Show View' });
  } catch (e) {
    app.error = String(e);
  }
}

/** Load Deck Crew notes from a .cuenotes file into a show. */
export async function importNotes(scope: Scope) {
  const path = await open({ title: 'Load Deck Crew notes', filters: NOTES_FILTER, multiple: false, directory: false });
  if (!path || Array.isArray(path)) return;
  const existing = app.notes.filter((n) => n.scope === scope.id).length;
  let replace = false;
  if (existing > 0) {
    replace = await ask(
      `“${scope.name}” already has ${existing} note${existing === 1 ? '' : 's'}. Replace them with the file's notes, or add the file's notes to them?`,
      { title: 'Load Deck Crew notes', kind: 'warning', okLabel: 'Replace', cancelLabel: 'Add' },
    );
  }
  try {
    const r = await invoke<{ imported: number; byNumber: number; unmatched: string[]; skipped: number; removed: number }>(
      'import_notes',
      { path, scope: scope.id, show: scope.name, replace },
    );
    const lines = [`Loaded ${r.imported} note${r.imported === 1 ? '' : 's'} into “${scope.name}”.`];
    if (r.removed) lines.push(`Replaced ${r.removed} existing note${r.removed === 1 ? '' : 's'}.`);
    if (r.byNumber) lines.push(`${r.byNumber} matched by cue number (this is a different copy of the show).`);
    if (r.skipped) lines.push(`${r.skipped} already here, skipped.`);
    if (r.unmatched.length) lines.push(`No matching cue for: ${r.unmatched.join(', ')}. These notes show “?” until you attach them to a cue.`);
    await message(lines.join('\n\n'), { title: 'Theater Show View' });
  } catch (e) {
    app.error = String(e);
  }
}

/** Save every show's notes (everything this app or its server holds) to one file. */
export async function exportAllNotes() {
  const day = new Date().toISOString().slice(0, 10);
  const path = await save({ title: 'Save all Deck Crew notes', defaultPath: `All notes ${day}.cuenotes`, filters: NOTES_FILTER });
  if (!path) return;
  try {
    const r = await invoke<{ notes: number; shows: number }>('export_all_notes', { path });
    await message(`Saved ${r.notes} note${r.notes === 1 ? '' : 's'} for ${r.shows} show${r.shows === 1 ? '' : 's'}.`, { title: 'Theater Show View' });
  } catch (e) {
    app.error = String(e);
  }
}

/** Load a file of every show's notes; each show's notes go back to that show. */
export async function importAllNotes() {
  const path = await open({ title: 'Load all Deck Crew notes', filters: NOTES_FILTER, multiple: false, directory: false });
  if (!path || Array.isArray(path)) return;
  let replace = false;
  if (app.notes.length > 0) {
    replace = await ask(
      "For each show in the file, replace that show's current notes with the file's, or add the file's notes to them? Shows not in the file are left alone.",
      { title: 'Load all Deck Crew notes', kind: 'warning', okLabel: 'Replace', cancelLabel: 'Add' },
    );
  }
  try {
    const r = await invoke<{ shows: number; summary: { imported: number; byNumber: number; unmatched: string[]; skipped: number; removed: number } }>(
      'import_all_notes',
      { path, replace },
    );
    const s = r.summary;
    const lines = [`Loaded ${s.imported} note${s.imported === 1 ? '' : 's'} for ${r.shows} show${r.shows === 1 ? '' : 's'}.`];
    if (s.removed) lines.push(`Replaced ${s.removed} existing note${s.removed === 1 ? '' : 's'}.`);
    if (s.byNumber) lines.push(`${s.byNumber} matched by cue number (a different copy of the show).`);
    if (s.skipped) lines.push(`${s.skipped} already here, skipped.`);
    if (s.unmatched.length) lines.push(`No matching cue for: ${s.unmatched.join(', ')}.`);
    lines.push("Notes for shows that aren't connected now appear when they connect.");
    await message(lines.join('\n\n'), { title: 'Theater Show View' });
  } catch (e) {
    app.error = String(e);
  }
}

// Show files: New, Open and Save As happen on the computer that runs the show;
// Save also works from an app with the edit passcode when the show has a file.

const SHOW_FILTER = [{ name: 'Theater Show View show', extensions: ['theatershow'] }];

/** This app runs the show, so it can start, open and save shows. */
export const managesShows = () => app.status?.settings.mode === 'standalone' && !app.status.clientOnly;

/** This app can save the show (to its file, or by choosing one). */
export const canSaveShow = () =>
  !!app.show && !app.status?.demo && canEdit() && (managesShows() || (app.status?.settings.mode === 'client' && app.show.hasFile));

/** Any camera password or device passcode that a show file could include. */
function hasPasswords() {
  return (
    app.cameras.some((c) => c.hasPassword) ||
    Object.values(app.devices).some((d) => Object.entries(d.config.fields ?? {}).some(([k, v]) => /pass/i.test(k) && v))
  );
}

/** Save the show to its file, or choose one. True once saved. */
export async function saveShow(): Promise<boolean> {
  if (!canSaveShow()) return false;
  if (!app.show?.hasFile) return saveShowAs();
  const info = await call<ShowInfo>('save_show');
  if (info) app.show = info;
  return !!info;
}

/** Save the show to a file chosen on this computer. True once saved. */
export async function saveShowAs(): Promise<boolean> {
  if (!managesShows()) return false;
  const name = app.show?.hasFile ? app.show.name : 'Show';
  const path = await save({ title: 'Save show', defaultPath: `${name}.theatershow`, filters: SHOW_FILTER });
  if (!path) return false;
  const passwords =
    hasPasswords() &&
    (await ask(
      'Put camera passwords and QLab passcodes in the show file? Anyone who has the file can read them. Left out, they stay on this computer and are kept when the show is opened here again.',
      { title: 'Save show', kind: 'warning', okLabel: 'Include', cancelLabel: 'Leave out' },
    ));
  try {
    app.show = await invoke<ShowInfo>('show_save_as', { path, passwords });
    return true;
  } catch (e) {
    app.error = String(e);
    return false;
  }
}

/** Before replacing the show: offer to save unsaved changes. False to stop. */
async function settleUnsaved(): Promise<boolean> {
  if (!app.show?.modified) return true;
  const r = await message(`“${app.show.name}” has changes that aren't saved.`, {
    title: 'Theater Show View',
    kind: 'warning',
    buttons: { yes: 'Save', no: "Don't Save", cancel: 'Cancel' },
  });
  if (r === 'Yes' || r === 'Save') return saveShow();
  return r === 'No' || r === "Don't Save";
}

/** Open a show file in place of the current show. */
export async function openShow() {
  if (!managesShows() || !(await settleUnsaved())) return;
  const path = await open({ title: 'Open show', filters: SHOW_FILTER, multiple: false, directory: false });
  if (!path || Array.isArray(path)) return;
  try {
    await invoke<string>('show_open', { path });
  } catch (e) {
    app.error = String(e);
  }
}

/** Start a new show, keeping this computer's devices and cameras if wanted. */
export async function newShow() {
  if (!managesShows() || !(await settleUnsaved())) return;
  const r = await message('Start a new show. Keep the devices and cameras you have now? Notes and TV screen boards start empty either way.', {
    title: 'New show',
    buttons: { yes: 'Keep devices and cameras', no: 'Start empty', cancel: 'Cancel' },
  });
  const keep = r === 'Yes' || r === 'Keep devices and cameras';
  if (!keep && r !== 'No' && r !== 'Start empty') return;
  try {
    await invoke('show_new', { keepEquipment: keep });
  } catch (e) {
    app.error = String(e);
  }
}

// Scripts. Importing and correcting the text happen on a Mac or Windows
// computer; anyone with edit access (an iPad with the edit passcode too) can
// place and move cue marks.

const SCRIPT_FILTER = [{ name: 'Script (PDF or Word)', extensions: ['pdf', 'docx'] }];

/** This app can import a script and correct its text. */
export const canImportScript = () => canEdit() && !app.status?.clientOnly && !app.status?.demo && (app.status?.settings.mode !== 'client' || app.status?.remote?.state === 'live');

/** Pick a PDF or Word file, read it, and open the review screen. */
export async function chooseScriptFile() {
  const path = await open({ title: 'Import a script', filters: SCRIPT_FILTER, multiple: false, directory: false });
  if (!path || Array.isArray(path)) return;
  try {
    app.error = '';
    const r = await invoke<{ script: Script }>('script_read', { path });
    app.scriptReview = { script: r.script, mode: 'import' };
  } catch (e) {
    app.error = String(e);
  }
}

/** Save the script as a Word file with a cue tag for each mark: to mark up
 *  offline (in Word, Google Docs, Pages) and import again. */
export async function exportScriptToWord() {
  if (!app.script) return;
  const name = (app.script.title || 'Script').replace(/[\\/:*?"<>|]/g, '').trim() || 'Script';
  const path = await save({ title: 'Export the script to Word', defaultPath: `${name} with cues.docx`, filters: [{ name: 'Word', extensions: ['docx'] }] });
  if (!path) return;
  try {
    app.error = '';
    const r = await invoke<{ tags: number; notes: number; notesLeftOut: number; marksLeftOut: number }>('script_export', { path });
    const n = (k: number, one: string, many = one + 's') => `${k} ${k === 1 ? one : many}`;
    const lines = [`Saved the script with ${n(r.tags, 'cue tag')}${r.notes ? `, ${n(r.notes, 'note')} in them` : ''}.`];
    if (r.notesLeftOut)
      lines.push(`${n(r.notesLeftOut, 'note')} left out: a tag holds one note, and timed notes have no tag. They stay in the show; importing the file again doesn't remove them.`);
    if (r.marksLeftOut) lines.push(`${n(r.marksLeftOut, 'cue mark')} with no cue number left out.`);
    lines.push('Mark it up in Word, Google Docs or Pages, then use Import again… Cues already in the script are not added twice.');
    await message(lines.join('\n\n'), { title: 'Theater Show View' });
  } catch (e) {
    app.error = String(e);
  }
}

/** Open the corrections screen with the current script. */
export function editScript() {
  if (app.script) app.scriptReview = { script: $state.snapshot(app.script) as Script, mode: 'edit' };
}

/** Send the reviewed script to the engine. True when done. */
export async function finishScriptReview(script: Script): Promise<boolean> {
  const mode = app.scriptReview?.mode;
  if (mode === 'edit') {
    const ok = (await call('update_script', { script })) !== undefined;
    if (ok) app.scriptReview = null;
    return ok;
  }
  const hadMarks = app.marks.length;
  const r = await call<{ kept: number; dropped: string[]; tags?: TagsPlaced }>('import_script', { script });
  if (!r) return false;
  app.scriptReview = null;
  app.scriptOpen = true;
  const lines: string[] = [];
  if (hadMarks) {
    lines.push(`${r.kept} of ${hadMarks} cue mark${hadMarks === 1 ? '' : 's'} found their lines in the new script.`);
    if (r.dropped.length) lines.push(`Not placed (their lines aren't in this script): cues ${r.dropped.join(', ')}.`);
  }
  const t = r.tags;
  if (t && t.linked + t.crew + t.unlinked.length + t.skipped > 0) {
    const n = (k: number, one: string, many = one + 's') => `${k} ${k === 1 ? one : many}`;
    const placed = [t.linked && n(t.linked, 'device cue'), t.crew && n(t.crew, 'Deck Crew cue'), t.notes && n(t.notes, 'note')].filter(Boolean);
    if (placed.length) lines.push(`From the cue tags in the file: ${placed.join(', ')} placed.`);
    if (t.unlinked.length)
      lines.push(
        `Not linked yet (their device isn't connected, or has no such cue): ${t.unlinked.join(' ')}. They're in the script, dimmed; click one to link it to its cue, and its note goes with it.`,
      );
    if (t.skipped) lines.push(`${n(t.skipped, 'tag')} already in the script, left as they were.`);
    if (t.dropped.length) lines.push(`Left out (their lines were deleted while checking the script): ${t.dropped.join(' ')}.`);
  }
  if (lines.length) await message(lines.join('\n\n'), { title: 'Import a script' });
  return true;
}

export async function removeScript() {
  const n = app.marks.length;
  if (await confirmAction(`Remove the script${n ? ` and its ${n} cue mark${n === 1 ? '' : 's'}` : ''}?`, 'Remove')) await call('clear_script');
}

export const saveCueMark = (mark: CueMark) => call<CueMark>('save_cue_mark', { mark });
export const saveCrews = (crews: Crew[]) => call<Crew[]>('save_crews', { crews });

/** What became of an imported script's cue tags. */
interface TagsPlaced {
  linked: number;
  crew: number;
  notes: number;
  unlinked: string[];
  skipped: number;
  dropped: string[];
}

/** A Deck Crew by letter (crew cues from before crews existed are crew A's). */
export const crewOf = (letter: string | undefined): Crew =>
  app.crews.find((c) => c.letter === (letter || 'A')) ?? { letter: letter || 'A', name: '', colour: '#888888' };
/** "Deck Crew A · SL deck" */
export const crewTitle = (c: Crew) => `Deck Crew ${c.letter}${c.name ? ` · ${c.name}` : ''}`;
export const deleteCueMark = (id: string) => call('delete_cue_mark', { id });

/** How the book usually calls a device's cues. */
export const DEFAULT_CUE_LABEL: Record<string, string> = { eos: 'LX', qlab: 'SQ', theatremix: 'TM', crew: 'D' };
/** The show Deck Crew cues in the script belong to (they have no device). */
export const CREW_SCOPE = 'script';
export const markText = (m: CueMark) => `${m.label || DEFAULT_CUE_LABEL[m.deviceKind] || 'Q'} ${m.cueNumber}`.trim();


// ── Following the script ─────────────────────────────────────────────────
// One app at a time moves through the script line by line (keys, a clicker or
// the on-screen buttons) and every app sees that line. The engine knows which
// connection follows; this app remembers the name the engine gave it.

/** Which connection this app is, to the engine, while it follows the script ('' = not following). */
let followHolder = $state('');
/** Set while this app means to follow: after a reconnect it takes the script back if no one else has. */
let wantFollow = false;

export const isFollower = () => !!followHolder && app.scriptLive.follower?.holder === followHolder;
/** Another app is following the script: its name. */
export const otherFollower = () => (app.scriptLive.follower && !isFollower() ? app.scriptLive.follower.name : '');
/** Any app may follow the script, view-only ones too: it moves only the shared line. */
export const canFollow = () => !!app.script && !app.status?.demo;

function deviceName() {
  const s = app.status?.settings;
  return s?.deviceName?.trim() || (app.status?.clientOnly ? 'An iPad or phone' : 'The computer running the show');
}

export async function followScript(takeOver = false): Promise<boolean> {
  if (!canFollow()) return false;
  const r = await call<{ following: boolean; holder?: string; by?: string }>('follow_script', { name: deviceName(), takeOver });
  if (!r) return false;
  if (!r.following) {
    if (!(await confirmAction(`${r.by} is following the script. Take over from it?`, 'Take over'))) return false;
    return followScript(true);
  }
  followHolder = r.holder ?? '';
  wantFollow = true;
  app.scriptOpen = true;
  return true;
}

export async function stopFollowingScript() {
  wantFollow = false;
  followHolder = '';
  await call('stop_following_script');
}

export const toggleFollowScript = () => (isFollower() ? stopFollowingScript() : followScript());

/** After every change of the live state: lost the script to another app, or (after a reconnect) take it back. */
function checkFollower() {
  const f = app.scriptLive.follower;
  if (followHolder && f?.holder !== followHolder) followHolder = '';
  if (wantFollow && !followHolder && !f && app.script) {
    wantFollow = false; // one try; followScript sets it again
    void followScript();
  } else if (f && !followHolder) wantFollow = false;
}

/** Move the line forward (1) or back (-1). */
export async function stepScript(dir: 1 | -1) {
  const blocks = app.script?.blocks;
  if (!blocks?.length || !isFollower()) return;
  const i = blocks.findIndex((b) => b.id === app.scriptLive.line);
  const j = Math.max(0, Math.min(blocks.length - 1, i < 0 ? 0 : i + dir));
  await setScriptLine(blocks[j].id);
}

/**
 * Line moves go to the engine one at a time, always for the latest line asked
 * for: sent together they could arrive out of order and leave the show on an
 * earlier line. Until they're done, news of an earlier move doesn't move the line back.
 */
let serverLine: number | null = null;
let wantedLine: number | null = null;
let linesInFlight = 0;

export async function setScriptLine(blockId: number) {
  if (!isFollower() || app.scriptLive.line === blockId) return;
  wantedLine = blockId;
  app.scriptLive.line = blockId; // move at once; the engine confirms
  if (linesInFlight > 0) return; // the move on its way sends this one next
  linesInFlight = 1;
  let sent: number | null = null;
  while (wantedLine != null && wantedLine !== sent) {
    const target: number = wantedLine;
    if ((await call('set_script_line', { blockId: target })) === undefined) {
      // Refused (another app took over, say): back to where the engine says the show is.
      wantedLine = null;
      app.scriptLive.line = serverLine;
      break;
    }
    sent = target;
  }
  linesInFlight = 0;
}

/** The keys that move the line, chosen on each device (a clicker usually sends Page Down / Page Up or arrows). */
const FOLLOW_KEYS = 'cueview.followKeys';
export const followKeys = $state<{ next: string; back: string }>({
  next: 'ArrowDown',
  back: 'ArrowUp',
  ...JSON.parse(localStorage.getItem(FOLLOW_KEYS) ?? '{}'),
});
export function saveFollowKeys() {
  localStorage.setItem(FOLLOW_KEYS, JSON.stringify(followKeys));
}
/** A key as people know it. */
export function keyName(k: string) {
  const names: Record<string, string> = {
    ArrowDown: '↓', ArrowUp: '↑', ArrowLeft: '←', ArrowRight: '→', ' ': 'Space', PageDown: 'Page Down', PageUp: 'Page Up', Enter: 'Return',
  };
  return names[k] ?? (k.length === 1 ? k.toUpperCase() : k);
}

// ── Text size ────────────────────────────────────────────────────────────
// The whole page scales, like a browser's zoom, chosen on each device.

const ZOOM_KEY = 'cueview.zoom';
export const ZOOM_STEPS = [0.7, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5];
export const zoom = $state({ scale: Number(localStorage.getItem(ZOOM_KEY)) || 1 });

export async function setZoom(scale: number) {
  zoom.scale = Math.min(2.5, Math.max(0.7, Math.round(scale * 100) / 100));
  localStorage.setItem(ZOOM_KEY, String(zoom.scale));
  await applyZoom();
}
export async function applyZoom() {
  // Android's web view has no page zoom: scale with CSS instead.
  if (/Android/i.test(navigator.userAgent)) {
    document.documentElement.style.setProperty('zoom', String(zoom.scale));
    return;
  }
  try {
    await invoke('set_zoom', { scale: zoom.scale });
  } catch {
    document.documentElement.style.setProperty('zoom', String(zoom.scale));
  }
}
export const zoomIn = () => setZoom(ZOOM_STEPS.find((z) => z > zoom.scale + 0.001) ?? 2.5);
export const zoomOut = () => setZoom([...ZOOM_STEPS].reverse().find((z) => z < zoom.scale - 0.001) ?? 0.7);

// ── Commands ─────────────────────────────────────────────────────────────
// Menu bar items (Mac, Windows) and keyboard shortcuts (every app) run the
// same commands. A shortcut may reach both the menu and the page: once is enough.

const lastRun: Record<string, number> = {};
export function runCommand(id: string) {
  const now = Date.now();
  if (now - (lastRun[id] ?? 0) < 400) return;
  lastRun[id] = now;
  switch (id) {
    case 'new_show': return void newShow();
    case 'open_show': return void openShow();
    case 'save_show': return void saveShow();
    case 'save_show_as': return void saveShowAs();
    case 'import_script': if (canImportScript()) void chooseScriptFile(); return;
    case 'settings': app.settingsOpen = true; return;
    case 'view_script': app.stageMode = false; app.scriptOpen = true; return;
    case 'view_stage': app.stageMode = !app.stageMode; return;
    case 'view_notes': app.stageMode = false; layout.notesVisible = !layout.notesVisible; return;
    case 'view_sidebar': layout.sidebarCollapsed = !layout.sidebarCollapsed; return;
    case 'follow_script': void toggleFollowScript(); return;
    case 'zoom_in': return void zoomIn();
    case 'zoom_out': return void zoomOut();
    case 'zoom_reset': return void setZoom(1);
  }
}

/** What the menu bar should offer now. */
export const menuState = () => ({
  managesShows: managesShows() && !app.status?.demo,
  canSave: canSaveShow(),
  canImport: canImportScript(),
  canFollow: canFollow(),
  following: isFollower(),
});

// ── Talk (the show's intercom) ────────────────────────────────────────────

/** Join talk on the server this app uses (its own when it shares). */
/** Who uses this app, for talk: others see "Eric (Booth)". Kept on this device. */
export const talkPerson = $state({ name: localStorage.getItem('cueview.talkName') ?? '' });

export function setTalkPerson(name: string) {
  talkPerson.name = name;
  localStorage.setItem('cueview.talkName', name.trim());
}

export async function joinTalk() {
  app.error = '';
  try {
    await invoke('talk_connect', { port: app.intercom?.port ?? 0, fingerprint: app.intercom?.fingerprint ?? '', person: talkPerson.name.trim() });
  } catch (e) {
    app.talk = { state: 'off', error: String(e) };
  }
}

/** Push-to-talk, all call, listen to a channel, join one, mute, deafen, a message, or leave. */
export async function talkAction(what: 'ptt' | 'allcall' | 'listen' | 'call' | 'join' | 'mute' | 'deaf' | 'message' | 'disconnect', args?: Record<string, unknown>) {
  try {
    await invoke('talk', { what, args: args ?? null });
  } catch (e) {
    app.error = String(e);
  }
}

let pttHeld = false;
/** Hold to talk (button or key); let go to stop. Safe to repeat. */
export function pushToTalk(on: boolean) {
  if (on === pttHeld || app.talk.state !== 'connected') {
    if (!on) pttHeld = false;
    if (!on && app.talk.transmitting && !app.talk.allCall) void talkAction('ptt', { on: false });
    return;
  }
  pttHeld = on;
  void talkAction('ptt', { on });
}

let allCallHeld = false;
/** Hold to talk to every channel at once (the stage manager's all call). */
export function allCall(on: boolean) {
  if (on === allCallHeld || (on && app.talk.state !== 'connected')) return;
  allCallHeld = on;
  void talkAction('allcall', { on });
}

/** Flash someone's screen: a person on talk, or everyone in a channel. */
export const callLight = (to: { session: number } | { channel: number }) => talkAction('call', to);

/** Hear another channel as well as the one joined, or stop. */
export const talkListen = (channel: number, on: boolean) => talkAction('listen', { channel, on });

/** The key held to talk, chosen on each computer. */
const TALK_KEY = 'cueview.talkKey';
export const talkKey = $state({ key: localStorage.getItem(TALK_KEY) ?? '`' });
export function saveTalkKey() {
  localStorage.setItem(TALK_KEY, talkKey.key);
}

/** The talk key that works while another app (QLab, Eos…) is in front:
 *  an accelerator such as `F13` or `Alt+Backquote`, or '' for none. */
const TALK_GLOBAL_KEY = 'cueview.talkGlobalKey';
export const talkGlobalKey = $state({ key: localStorage.getItem(TALK_GLOBAL_KEY) ?? '' });
export async function setTalkGlobalKey(key: string) {
  try {
    await invoke('talk_global_key', { key });
    talkGlobalKey.key = key;
    localStorage.setItem(TALK_GLOBAL_KEY, key);
  } catch (e) {
    app.error = String(e);
  }
}

const IS_MAC = /Mac/i.test(navigator.userAgent);
/** `Alt+Backquote` → `⌥\`` on a Mac, `Alt+\`` elsewhere. */
export function accelName(accel: string) {
  if (!accel) return 'None';
  const mods: Record<string, string> = IS_MAC
    ? { Control: '⌃', Alt: '⌥', Shift: '⇧', Super: '⌘' }
    : { Control: 'Ctrl+', Alt: 'Alt+', Shift: 'Shift+', Super: 'Win+' };
  const keys: Record<string, string> = {
    Backquote: '`', Minus: '-', Equal: '=', BracketLeft: '[', BracketRight: ']', Backslash: '\\', Semicolon: ';', Quote: "'",
    Comma: ',', Period: '.', Slash: '/', Space: 'Space', ArrowUp: '↑', ArrowDown: '↓', ArrowLeft: '←', ArrowRight: '→',
  };
  return accel
    .split('+')
    .map((p) => mods[p] ?? keys[p] ?? p.replace(/^Key|^Digit/, '').replace(/^Numpad/, 'Num '))
    .join('');
}

/** The accelerator for a key press: modifiers, then the key's position
 *  (`e.code`), so it reads the same whatever the keyboard layout. */
export function accelOf(e: KeyboardEvent) {
  const mods = [e.ctrlKey && 'Control', e.altKey && 'Alt', e.shiftKey && 'Shift', e.metaKey && 'Super'].filter(Boolean);
  return [...mods, e.code].join('+');
}

// Talk is managed on the server: channels, and muting or removing people (edit passcode).
export const talkAddChannel = (name: string) => call('talk_add_channel', { name });
export const talkRenameChannel = (id: number, name: string) => call('talk_rename_channel', { id, name });
export const talkRemoveChannel = (id: number) => call('talk_remove_channel', { id });
export const talkMuteUser = (session: number, mute: boolean) => call('talk_mute_user', { session, mute });
export const talkKickUser = (session: number) => call('talk_kick_user', { session });
