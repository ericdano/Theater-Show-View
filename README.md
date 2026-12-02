# Cue View 2

A dashboard for everything in your show, rebuilt in Rust with [Tauri 2](https://tauri.app) for macOS, Windows and iOS.

This is a rewrite of [Cue View](https://github.com/stagehacks/Cue-View) (Electron). The original code is kept in [`legacy/`](legacy/) for reference and is tagged `electron-baseline`.

## What it does today

- **QLab 4 & 5**: workspaces (with passcodes), cue lists, groups, playhead, running cues with elapsed and remaining time, colors, cue notes.
- **ETC Eos**: every cue list, active and pending cue, times, follow/hang, mark/block/assert flags, cue notes.
- **Connections that recover on their own.** Each device has its own connection with a heartbeat. If the device drops or stops answering, Cue View notices, shows why, and keeps retrying. The wait between tries starts at 0.5 s and grows to at most 10 s.
- **Discovery that keeps running**: Bonjour for QLab, plus a sweep of each local subnet every minute for QLab (port 53000) and Eos (port 3037). Link-local 169.254.x.x networks are included.
- **Stagehand notes**: notes attached to cues (see below), with a full-screen *Stage view* for crew.

## Cue View server

One computer talks to the show devices, and every other Cue View app connects to it:

```text
 lighting / show network (10.98.1.x)          general network (10.98.10.x)
 ┌──────┐ ┌──────────┐                          ┌──────────┐ ┌──────────┐
 │ QLab │ │ Eos      │                          │ SM laptop│ │ crew iPad│ …
 └──┬───┘ └────┬─────┘                          └────┬─────┘ └────┬─────┘
    └──── one connection each ────┐       ┌──── TCP port 47100 ───┘
                              ┌───┴───────┴───┐
                              │ Cue View      │
                              │ server        │
                              └───────────────┘
```

- **Each console and QLab machine is contacted once**, however many apps are watching.
- **Apps connect by the server's IP address** on TCP port 47100. Nothing relies on broadcast or Bonjour, so apps can sit on other routed subnets. Only that one port needs to be allowed through.
- **Bonjour and the discovery sweep can be limited to chosen networks**, such as `10.98.1.0/24`, so that traffic stays on the show network. A server with two network ports can also accept apps on just one of them.
- **Notes live on the server**, so every iPad shows the same notes, and edits appear everywhere instantly.
- **Two passcodes**: a *view* passcode for crew devices (watch only) and an *edit* passcode for SM/operators (notes and devices).
- **Apps reconnect by themselves** if the server restarts or the network drops.

Two ways to run a server:

1. **Any Cue View desktop app**: open Settings ▸ *Act as a Cue View server*.
2. **Headless** (rack Mac mini, Windows PC, Raspberry Pi):

   ```sh
   CUEVIEW_EDIT_PASSCODE=… CUEVIEW_VIEW_PASSCODE=… \
     cueview-server --data-dir /srv/cueview --network 10.98.1.0/24
   ```

   `cueview-server --help` lists every option. Add devices from any app connected with the edit passcode.

On each app, open Settings ▸ *Connect to a Cue View server* and enter the server's address and a passcode.

Traffic is not encrypted, so use it on show networks you control.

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

## QLab access

With no passcode, QLab 5 gives view-only OSC access and won't push live updates. Cue View then polls instead: the playhead and running cues several times a second, and the cue lists every few seconds. For instant updates, give a passcode more OSC access in QLab's workspace settings and enter it in the device's settings in Cue View.

Notes are saved automatically in the app's data folder (`notes.json`, next to `devices.json`), or on the server in server mode.

**Saving and loading a show's notes:** *Save…* and *Load…* in the notes panel write and read a `.cuenotes` file for the show that's open. When loading:
- Each note goes back on its cue by the cue's permanent ID if it's the same QLab file. Otherwise it's matched by cue number, for example a copy of the show on another machine, or a remount.
- Notes whose cue can't be found are still loaded and listed.
- If the show already has notes, you choose **Replace** or **Add**.
- Loading the same file twice doesn't create duplicates.

## Developing

Requirements: Rust (stable), Node 20+.

```sh
npm install
npm run tauri dev                 # run the app
cargo test --workspace            # unit tests + end-to-end reconnect and relay tests
cargo run -p cueview-server -- --help
cargo run -p cueview-core --example probe -- qlab 127.0.0.1 10   # connect and print what arrives
cargo run -p cueview-core --example probe -- scan                # one discovery sweep
cargo run -p cueview-core --example probe -- remote 127.0.0.1:47100 PASSCODE
```

Set `RUST_LOG=cueview_core=trace` to log every OSC message sent and received.

### Layout

| Path | What |
| --- | --- |
| `crates/core/src/device.rs` | Connection lifecycle, reconnects, device manager |
| `crates/core/src/qlab.rs`, `eos.rs` | Protocol logic (no sockets, no UI; unit-tested) |
| `crates/core/src/notes.rs` | Which note is in effect, next-note preview, storage |
| `crates/core/src/discovery.rs`, `net.rs` | Bonjour + subnet sweep, network limits |
| `crates/core/src/server.rs`, `client.rs` | Sharing with other apps; connecting to a server |
| `crates/core/src/osc.rs` | SLIP framing for OSC over TCP |
| `crates/server/` | Headless `cueview-server` |
| `src-tauri/src/lib.rs` | App host: settings, standalone / client mode |
| `src/lib/` | Svelte UI: sidebar, cue table, notes panel, stage view |

### iOS

`npm run tauri ios init` then `npm run tauri ios dev`. The app needs the Local Network permission. Bonjour and receiving multicast traffic on iOS also need Apple's multicast networking entitlement, which you have to request from Apple. Until then the subnet sweep and manually added devices still work.

## License

Cue View 2 is licensed under the **GNU General Public License v3.0 or later** (see `LICENSE`).

The original Electron code in `legacy/` remains under its upstream license (`LICENSE-upstream-GPLv2`).
