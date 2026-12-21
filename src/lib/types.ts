// Shapes of the data the Rust backend sends (see src-tauri/src/*.rs).

export type DeviceKind = 'qlab' | 'eos' | 'theatremix';

export interface DeviceConfig {
  id: string;
  kind: DeviceKind;
  name: string;
  host: string;
  port: number;
  fields: Record<string, string>;
  /** False when disconnected by the user (kept, but not connected). */
  enabled: boolean;
  /** Optional group in the device list, e.g. a theatre. Empty = ungrouped. */
  group: string;
}

export interface DeviceStatus {
  state: 'connecting' | 'live' | 'waiting' | 'off';
  detail: string;
  attempt: number;
  retryInMs: number;
}

export interface CueRow {
  id: string;
  number: string;
  name: string;
  type?: string;
  color?: string;
  armed?: boolean;
  flagged?: boolean;
  broken?: boolean;
  depth: number;
  preWait?: number;
  postWait?: number;
  duration?: number;
  continueMode?: number;
  notes?: string;
  isGroup?: boolean;
  // Eos
  follow?: number;
  hang?: number;
  mark?: string;
  block?: string;
  assert?: string;
  scene?: string;
  parts?: number;
}

export interface CueList {
  id: string;
  name: string;
  type?: string;
  cues: CueRow[];
}

export interface QlabWorkspace {
  id: string;
  name: string;
  version: string;
  permission: 'connecting' | 'ok' | 'badpass' | 'denied';
  hasPasscode: boolean;
  /** Access QLab granted: 'view' | 'edit' | 'control' (QLab 5), '' (QLab 4). */
  access: string;
  /** True when QLab won't push updates (view-only access) and Theater Show View polls. */
  polling: boolean;
  loading: number;
  lists: CueList[];
}

export interface QlabStructure {
  kind: 'qlab';
  version: string;
  workspaces: QlabWorkspace[];
}

export interface EosStructure {
  kind: 'eos';
  version: string;
  show: string;
  scope: string;
  lists: CueList[];
}

/** TheatreMix reports no cue list: `lists[0]` holds the cues seen firing this session. */
export interface TmixStructure {
  kind: 'theatremix';
  version: string;
  show: string;
  scope: string;
  lists: CueList[];
}

export type Structure = QlabStructure | EosStructure | TmixStructure | null;

export interface QlabWorkspaceLive {
  playheads: Record<string, string | null>;
  running: string[];
  paused: string[];
  elapsed: Record<string, number>;
}

export interface QlabLive {
  workspaces: Record<string, QlabWorkspaceLive>;
}

export interface TmixCue {
  number: string;
  text: string;
  /** red | yellow | green | blue | purple, or '' */
  colour: string;
  /** Unix time in ms when it fired. */
  at: number;
}

export interface TmixLive {
  /** The cue that fired last; null until one fires after connecting. */
  current: TmixCue | null;
  /** Most recent first. */
  history: TmixCue[];
  subscribed: boolean;
  /** TheatreMix refused: it already notifies its maximum of five programs. */
  subscribeFailed: boolean;
}

export interface EosLive {
  active: { id: string; percent: number } | null;
  pending: string | null;
}

export interface Device {
  config: DeviceConfig;
  status: DeviceStatus;
  defaultName: string;
  structure: Structure;
  live: QlabLive | EosLive | TmixLive | null;
}

export type Trigger = 'go' | 'standby';

export interface Note {
  id: string;
  scope: string;
  scopeName: string;
  cueId: string;
  cueNumber: string;
  cueName: string;
  trigger: Trigger;
  title: string;
  body: string;
  /** Seconds into the cue when the note goes up (QLab); absent or 0 = on the GO. */
  at?: number | null;
  updatedAt: number;
}

export interface ActiveNote {
  noteId: string | null;
  cueId: string | null;
  inferred: boolean;
  manual: boolean;
  nextNoteId: string | null;
}

export interface Found {
  kind: DeviceKind;
  name: string;
  host: string;
  port: number;
  via: 'bonjour' | 'scan';
}

/** A cue context the UI works in: one QLab workspace or one Eos show. */
export interface Scope {
  id: string;
  name: string;
  lists: CueList[];
}

export interface CameraStatus {
  /** idle: nobody watching · connecting · live · waiting: retrying after an error (see detail) */
  state: 'idle' | 'connecting' | 'live' | 'waiting';
  detail: string;
  /** Picture size once known, else 0. */
  width: number;
  height: number;
  /** Apps watching now. */
  viewers: number;
}

/** An RTSP camera the server (or this app) relays. The password stays on the server. */
export interface Camera {
  id: string;
  name: string;
  /** rtsp:// address without user name or password. */
  url: string;
  username: string;
  hasPassword: boolean;
  status: CameraStatus;
}

export type Role = 'view' | 'edit';

export interface Settings {
  mode: 'standalone' | 'client' | 'demo';
  serverAddress: string;
  serverPasscode: string;
  deviceName: string;
  share: {
    enabled: boolean;
    port: number;
    listen: string;
    viewPasscode: string;
    editPasscode: string;
    name: string;
  };
  networks: string[];
  /** Desktop: don't look for new versions in the background. */
  skipUpdateChecks: boolean;
}

export interface RemoteStatus {
  state: 'connecting' | 'live' | 'waiting' | 'rejected';
  detail: string;
  address: string;
  server: string;
  role: Role | null;
  retryInMs: number;
}

export interface AppStatus {
  settings: Settings;
  role: Role;
  remote: RemoteStatus | null;
  share: { running: boolean; port: number | null; clients: number; error: string } | null;
  addresses: { interface: string; address: string; prefix: number }[];
  /** iOS: this app only connects to a Theater Show View server. */
  clientOnly?: boolean;
  /** Running the built-in demo show. */
  demo?: boolean;
  /** How this build updates itself: Sparkle (macOS), the Tauri updater (Windows), or not at all. */
  updates?: 'sparkle' | 'windows' | null;
}

/** A Stage view board saved on the server by name, for TV screens. */
export interface ServerBoard {
  name: string;
  /** The Stage view layout: see stage.svelte.ts (`BoardLayout`). */
  layout: unknown;
  /** Unix time in ms. */
  updatedAt: number;
}

/** The open show (see crates/core/src/show.rs). */
export interface ShowInfo {
  name: string;
  /** The show file's name, without its folder; empty until first saved. */
  file: string;
  hasFile: boolean;
  /** Changed since it was last saved. */
  modified: boolean;
  /** Passwords go into the file when it's saved. */
  passwords: boolean;
}
