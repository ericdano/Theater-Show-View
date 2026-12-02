# Cue View 2

A dashboard for everything in your show, rebuilt in Rust with [Tauri 2](https://tauri.app) for macOS, Windows and iOS.

This is a rewrite of [Cue View](https://github.com/stagehacks/Cue-View) (Electron). The original code is kept in [`legacy/`](legacy/) for reference and is tagged `electron-baseline`.

## What it does today

- **QLab 4 & 5**: workspaces (with passcodes), cue lists, groups, playhead, running cues with elapsed and remaining time, colors, cue notes.
- **ETC Eos**: every cue list, active and pending cue, times, follow/hang, mark/block/assert flags, cue notes.
- **Connections that recover on their own.** Each device has its own connection with a heartbeat. If the device drops or stops answering, Cue View notices, shows why, and keeps retrying. The wait between tries starts at 0.5 s and grows to at most 10 s.
- **Discovery that keeps running**: Bonjour for QLab, plus a sweep of each local subnet every minute for QLab (port 53000) and Eos (port 3037). Link-local 169.254.x.x networks are included.
- **Stagehand notes**: notes attached to cues (see below), with a full-screen *Stage view* for crew.

## Stagehand notes

Click ◇ next to any cue to attach a note to it. A note stays on screen from its cue until the next note's cue:

> Cue 3 has a note. QLab GOes 3, 4, 5… the note from 3 stays up. At cue 9, which has the next note, the screen switches to that note.

- Notes follow the cue's permanent ID, so renumbering cues doesn't break them.
- If the operator jumps back in rehearsal, the note shown is the latest note at or before the cue that was fired.
- A note can instead appear when its cue goes to **standby** rather than when it's fired.
- If Cue View opens mid-show, it works out the current note from the playhead.
- The next note and its cue number are always previewed.
- A note with no text clears the screen from its cue on.
- Tap a note in the list to show it now, as a manual override.
- In QLab, a zero-length cue such as a Memo never registers as running. Cue View counts it as fired when the playhead steps from it to the next cue.

Notes are saved in the app's data folder (`notes.json`), next to `devices.json`.

## Developing

Requirements: Rust (stable), Node 20+.

```sh
npm install
npm run tauri dev          # run the app
cd src-tauri && cargo test # unit tests + reconnect test against a fake QLab
cargo run --example probe -- qlab 127.0.0.1 10   # headless: connect and print what arrives
cargo run --example probe -- scan                # headless: one discovery sweep
```

Set `RUST_LOG=cueview_lib=trace` to log every OSC message sent and received.

### Layout

| Path | What |
| --- | --- |
| `src-tauri/src/device.rs` | Connection lifecycle, reconnects, device manager |
| `src-tauri/src/qlab.rs`, `eos.rs` | Protocol logic (no sockets, no UI; unit-tested) |
| `src-tauri/src/notes.rs` | Which note is in effect, next-note preview, storage |
| `src-tauri/src/discovery.rs` | Bonjour + subnet sweep |
| `src-tauri/src/osc.rs` | SLIP framing for OSC over TCP |
| `src/lib/` | Svelte UI: sidebar, cue table, notes panel, stage view |

### iOS

`npm run tauri ios init` then `npm run tauri ios dev`. The app needs the Local Network permission. Bonjour and receiving multicast traffic on iOS also need Apple's multicast networking entitlement, which you have to request from Apple. Until then the subnet sweep and manually added devices still work.

## License

Cue View 2 is licensed under the **GNU General Public License v3.0 or later** (see `LICENSE`).

The original Electron code in `legacy/` remains under its upstream license (`LICENSE-upstream-GPLv2`).
