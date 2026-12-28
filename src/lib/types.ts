// Shapes of the data the Rust backend sends (see src-tauri/src/*.rs).

export type DeviceKind = 'qlab' | 'eos' | 'theatremix' | 'music';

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

/** What the music player on the show computer is playing (the Music device's `live`). */
export interface MusicLive {
  /** closed: the player isn't open; denied: not allowed to ask it; unavailable: no player this computer can read. */
  state: 'playing' | 'paused' | 'stopped' | 'closed' | 'denied' | 'unavailable' | 'error';
  detail?: string;
  /** The app playing, when it isn't Apple Music on a Mac. */
  player?: string;
  title: string;
  artist: string;
  album: string;
  /** Seconds; absent for a stream. */
  duration?: number;
  /** Seconds into the track when this was sent. */
  position?: number;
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
  /** A USB camera on the computer running the show, instead of an RTSP address. */
  usb?: UsbSource;
  /** The audio source heard with this camera (empty or absent: none). */
  audio?: string;
  status: CameraStatus;
}

/** The input an audio source captures, on the computer running the show. */
export interface AudioInput {
  /** The system's id for the input; empty = the computer's default input. */
  device: string;
  deviceName: string;
  /** One channel (0 = the first), or null for every channel mixed to mono. */
  channel: number | null;
}

export interface AudioStatus {
  /** idle: nobody listening · starting · live · waiting: retrying after an error · unavailable */
  state: 'idle' | 'starting' | 'live' | 'waiting' | 'unavailable';
  detail: string;
  listeners: number;
  /** Sending into TheaterTalk: off · connecting · live · waiting */
  talk: 'off' | 'connecting' | 'live' | 'waiting';
  talkDetail: string;
}

/** A TheaterTalk server and channel an audio source is sent into. */
export interface TalkInfo {
  host: string;
  port: number;
  channel: string;
  hasPassword: boolean;
}

/** A feed from the booth (or any input) on the computer running the show. */
export interface AudioSource {
  id: string;
  name: string;
  input: AudioInput;
  /** Opus bits a second. */
  bitrate: number;
  talk?: TalkInfo;
  status: AudioStatus;
}

export interface AudioInputs {
  /** False when the computer running the show can't capture audio (only Mac and Windows can). */
  supported: boolean;
  devices: { id: string; name: string; channels: number; default: boolean }[];
}

export interface UsbSource {
  /** The system's id for the camera. */
  device: string;
  deviceName: string;
  width: number;
  height: number;
  fps: number;
}

export interface UsbCameras {
  /** False when the computer running the show can't use USB cameras (only Mac and Windows can). */
  supported: boolean;
  devices: { id: string; name: string }[];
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
    /** Talk (the built-in intercom) is on unless set. */
    talkOff: boolean;
    /** 0: talk's default port, 64738. */
    talkPort: number;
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
  /** This app can join talk (Mac and Windows for now). */
  talk?: boolean;
  /** A talk key that works with another app in front (computers). */
  globalKeys?: boolean;
}

/** Talk's server, as the server sees it (every app gets this). */
export interface Intercom {
  running: boolean;
  port: number;
  /** The server certificate (SHA-256): apps trust it without asking. */
  fingerprint?: string;
  error: string;
  channels: { id: number; parent: number | null; name: string }[];
  users: IntercomUser[];
}

export interface IntercomUser {
  session: number;
  name: string;
  channel: number;
  talking: boolean;
  muted: boolean;
  deafened: boolean;
  /** Muted by the show's operator. */
  serverMuted: boolean;
  /** e.g. "Theater Show View 2.7.0 (macos)" or "Mumble 1.5 (iOS)". */
  client: string;
}

/** This app's own talk connection. */
export interface TalkState {
  state: 'off' | 'connecting' | 'connected' | 'reconnecting';
  error?: string;
  notice?: string;
  ownSession?: number | null;
  ownChannel?: number | null;
  selfMute?: boolean;
  selfDeaf?: boolean;
  /** Muted by the show's operator. */
  serverMuted?: boolean;
  /** Sending now (the button is held and not muted). */
  transmitting?: boolean;
  /** The all-call button is held: talking to every channel. */
  allCall?: boolean;
  /** Channels heard as well as the one joined. */
  listening?: number[];
}

export interface TalkMessage {
  sender: string;
  text: string;
  private: boolean;
  at: number;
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

/** Scripts (see crates/core/src/script). */
export type BlockKind = 'title' | 'act' | 'scene' | 'song' | 'underscore' | 'transition' | 'direction' | 'dialogue' | 'lyric';

export interface ScriptBlock {
  /** Stable: cue marks point at it. */
  id: number;
  kind: BlockKind;
  speaker?: string;
  /** Lyric lines are separated by newlines. */
  text: string;
  /** Page in the source PDF (absent for Word files). */
  page?: number;
  /** Blocks with the same number were printed side by side. */
  parallel?: number;
  /** In a side-by-side group: 1 for the right-hand column (absent for the left). */
  column?: number;
  /** Song number. */
  number?: number;
}

export interface Script {
  title: string;
  source: string;
  blocks: ScriptBlock[];
  /** Cue tags typed into the file ({LX 12}, {DA 3: …}), taken out of the text; placed as cues on import. */
  tags?: ScriptTag[];
}

/** A cue tag found in an imported script file. */
export interface ScriptTag {
  blockId: number;
  at: number;
  /** LX, SQ, VX, TM, DA, DB… */
  label: string;
  kind: DeviceKind | 'crew';
  /** A Deck Crew cue's crew letter. */
  crew?: string;
  number: string;
  title?: string;
  body?: string;
  standby?: boolean;
  /** As written. */
  text: string;
}

/** One of the show's Deck Crews. */
export interface Crew {
  letter: string;
  name: string;
  /** #rrggbb */
  colour: string;
}

/** A device cue placed in the script. */
export interface CueMark {
  id: string;
  blockId: number;
  /** Character offset in the block's text where the cue is called. */
  at: number;
  scope: string;
  scopeName: string;
  cueId: string;
  cueNumber: string;
  cueName: string;
  /** 'crew': a Deck Crew cue with no device (scope 'script', cue id = the mark's id). */
  deviceKind: DeviceKind | 'crew' | '';
  /** What the book calls it: LX, SQ, Fly… */
  label: string;
  /** A Deck Crew cue's crew (letter). */
  crew?: string;
  /** A note waiting for an unlinked cue (placed from a tag): it goes on the device's cue once linked. */
  note?: { title: string; body: string; standby: boolean } | null;
  updatedAt?: number;
}

export interface ScriptLive {
  /** The mark whose cue fired last. */
  current: string | null;
  firedAt: number;
  /** Each show's cue on standby: scope → cue id. */
  standby: Record<string, string>;
  /** The one app moving through the script line by line, if any. */
  follower?: { holder: string; name: string; since: number } | null;
  /** The line (block id) the show is on: moved by the follower and by marked cues firing. */
  line?: number | null;
  /** The Deck Crew cue (mark id) the show has reached. */
  crew?: string | null;
}

export interface ScriptState {
  script: Script | null;
  marks: CueMark[];
  crews?: Crew[];
  live: ScriptLive;
}

