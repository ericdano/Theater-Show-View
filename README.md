# Theater Show View

A dashboard for everything in your show, rebuilt in Rust with [Tauri 2](https://tauri.app) for macOS, Windows and iOS.

This is a rewrite of [Cue View](https://github.com/stagehacks/Cue-View) (Electron). The original code is kept in [`legacy/`](legacy/) for reference and is tagged `electron-baseline`.

## What it does today

- **QLab 4 & 5**: workspaces (with passcodes), cue lists, groups, playhead, running cues with elapsed and remaining time, colors, cue notes.
- **ETC Eos**: every cue list, active and pending cue, times, follow/hang, mark/block/assert flags, cue notes.
- **TheatreMix**: show name and each cue as it fires (number, text, colour), with a list of what fired this session. See [TheatreMix](#theatremix).
- **Connections that recover on their own.** Each device has its own connection with a heartbeat. If the device drops or stops answering, Theater Show View notices, shows why, and keeps retrying. The wait between tries starts at 0.5 s and grows to at most 10 s.
- **Discovery when you ask for it**: *Scan for devices* listens for QLab's Bonjour announcements and sweeps each local subnet for QLab (TCP 53000), Eos (TCP 3037) and TheatreMix (UDP 32000). Nothing scans in the background. Link-local 169.254.x.x networks are included.
- **Stage Crew notes**: notes attached to cues (see below), with a full-screen *Stage view* for crew.
  - **Timed notes (QLab)**: a note can go up a set time into its cue (say 1:23 into a song). While the cue runs, the timed note is *Up next* with a countdown; when QLab's elapsed time passes it, it goes up. Several notes can share a cue.
  - **Load from CSV** (Mac and Windows): one note per row, `App type, Cue number, Time into the cue, Note`, e.g. `QLab,5,1:23,Fly in the drop` or `EOS,10,,Curtain needs to go fast!`. App type is QLab, EOS (or ETC, Ion, Gio) or TheatreMix; the time is for QLab and may be blank; a header row is fine. Cues are matched by number (Eos `1/10` names the list), and a preview shows what matched before anything loads. See [docs/stage-crew-notes-example.csv](docs/stage-crew-notes-example.csv).
- **Stage view**: a board of panels crew arrange for themselves. Notes are kept in one place:
  - **Now & next** (one per device): what's running with time left, the cue on standby and the cues after it. Cues only.
  - **Cue list** (one per device): read-only, following the cue on standby.
  - **Stage Crew notes**: the notes of every device together. *Now & next* shows a card per device with the note in effect and the next note (flagged *Get ready* when crew must act before the GO); *Every note* lists them all, grouped by show. In Arrange mode, choose which devices it covers (all by default, including ones added later).

  On a phone, panels stack full width in one scrolling column (Arrange moves them with ↑ ↓), and the device list opens over the page from the » button on the slim strip at the left.

  Press **Arrange** to move panels (drag the title bar, or arrow keys), resize them (drag the right edge, the bottom edge or the ◢ corner, or Shift+arrows), add and remove them, or switch what a panel shows. Text scales with each panel. The arrangement is saved on each crew device. Until someone arranges it, there's a Now & next panel per device across the top and Stage Crew notes across the bottom.

## Theater Show View server

One computer talks to the show devices, and every other Theater Show View app connects to it:

```text
 lighting / show network (10.98.1.x)          general network (10.98.10.x)
 ┌──────┐ ┌──────────┐                          ┌──────────┐ ┌──────────┐
 │ QLab │ │ Eos      │                          │ SM laptop│ │ crew iPad│ …
 └──┬───┘ └────┬─────┘                          └────┬─────┘ └────┬─────┘
    └──── one connection each ────┐       ┌──── TCP port 47100 ───┘
                              ┌───┴───────┴───┐
                              │ Theater Show View      │
                              │ server        │
                              └───────────────┘
```

- **Each console and QLab machine is contacted once**, however many apps are watching.
- **Apps connect by the server's IP address** on TCP port 47100. Nothing relies on broadcast or Bonjour, so apps can sit on other routed subnets. Only that one port needs to be allowed through.
- **Scans (Bonjour and the subnet sweep) can be limited to chosen networks**, such as `10.98.1.0/24`, so that traffic stays on the show network. A server with two network ports can also accept apps on just one of them.
- **Notes live on the server**, so every iPad shows the same notes, and edits appear everywhere instantly.
- **Two passcodes**: a *view* passcode for crew devices (watch only) and an *edit* passcode for SM/operators (notes and devices).
- **Apps reconnect by themselves** if the server restarts or the network drops.

Two ways to run a server:

1. **Any Theater Show View desktop app**: open Settings ▸ *Act as a Theater Show View server*.
2. **Headless** (rack Mac mini, Windows PC, Raspberry Pi):

   ```sh
   CUEVIEW_EDIT_PASSCODE=… CUEVIEW_VIEW_PASSCODE=… \
     cueview-server --data-dir /srv/cueview --network 10.98.1.0/24
   ```

   `cueview-server --help` lists every option. Add devices from any app connected with the edit passcode.

**Apps start in server mode by default.** On first launch the app asks for the server's address and passcode. Using a device on its own, talking to QLab and the consoles directly, is a deliberate switch: on that first screen, or later in Settings. This means a crew device left at its defaults never contacts a show device itself. A saved choice is kept.

Traffic is not encrypted, so use it on show networks you control.

## Stage Crew notes

Click ◇ next to any cue to attach a note to it. A note stays on screen from its cue until the next note's cue:

> Cue 3 has a note. QLab GOes 3, 4, 5… the note from 3 stays up. At cue 9, which has the next note, the screen switches to that note.

- Notes follow the cue's permanent ID, so renumbering cues doesn't break them.
- If the operator jumps back in rehearsal, the note shown is the latest note at or before the cue that was fired.
- A note can be marked **before the GO** (standby). It's flagged *Get ready* as soon as its cue is on standby, so crew can act before the GO, and becomes the current note when the cue fires. It never hides the note for a cue that's still running.
- If Theater Show View opens mid-show, it works out the current note from the playhead.
- The next note and its cue number are always previewed.
- A note with no text clears the screen from its cue on.
- Tap a note in the list to show it now, as a manual override.
- In QLab, a zero-length cue such as a Memo never registers as running. Theater Show View counts it as fired when the playhead steps from it to the next cue.

### Saving and loading notes

Use **Save notes…** and **Load notes…** at the top of the notes panel. Notes are saved per show (QLab workspace or Eos show file) to a `.cuenotes` file, which you can keep with the show files or copy to another Theater Show View server.

When loading, choose **Replace** to swap out the show's current notes, or **Add** to merge them in. Loaded notes are matched to cues by cue ID first and by cue number second, so a file still works with a copy of the workspace. Theater Show View reports any notes it couldn't match. Loading needs edit access; saving needs only view access.

Notes added or edited on iPads and iPhones are stored by the server (the computer sharing its devices, or `cueview-server`), together with everyone else's, and saved there as they change. To back up or move **every** show's notes at once, use **Settings ▸ Stage Crew notes ▸ Save all notes…** and **Load all notes…**. Each show's notes go back to that show; notes for a show that isn't connected yet wait until it connects.

## Demo show

**Try the demo** on the connect screen (or **Settings ▸ Demo show**) runs a simulated QLab workspace and Eos console inside the app, on the loopback interface, with a short scripted show and Stage Crew notes. It uses the normal device connections, so everything works as with real equipment, but nothing touches the network and nothing is saved. It's there for App Review and for trying the app; see `crates/core/src/demo.rs`.

## TheatreMix

Theater Show View uses TheatreMix's OSC API (UDP port 32000, nothing to turn on). It only listens: it never fires, moves or edits cues.

TheatreMix reports cues as they fire, and nothing else. So Theater Show View shows:
- the cue that fired last, large, with its text, colour and how long ago;
- every cue fired this session, latest first;
- Stage Crew notes, attached by cue number. You can add a note at any cue number, even one that hasn't fired yet (*Add a Stage Crew note at cue …*). Like QLab and Eos notes, a note stays up until the next note's cue fires, and *Up next* shows the next note after the last cue.

TheatreMix doesn't report its cue list, the next cue, DCA assignments or mutes, so Theater Show View can't show them. After connecting, it doesn't know the current cue until the next GO.

TheatreMix sends cue events to at most **five** programs. Crew devices should connect through a Theater Show View server, which uses one of the five for everyone. If TheatreMix refuses, Theater Show View says so and keeps retrying.

## QLab access

No QLab passcode is needed. Theater Show View only reads from QLab, so the view access QLab gives a connection without a passcode is enough. QLab doesn't push live updates to view-only connections, so Theater Show View asks for changes instead:
- the playhead and running cues 5 times a second;
- the cue lists every few seconds;
- cue details on a rolling cycle.

A passcode with more OSC access is optional. It only makes edits to the cue list show up instantly instead of within a few seconds.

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

### Test builds

- **macOS**: `scripts/build-mac.sh` builds a universal app (Apple silicon and Intel) plus `cueview-server`, in `target/universal-apple-darwin/release/bundle/dmg/`.
- **iPad / iPhone**: `scripts/build-ios.sh` (see [iOS and iPadOS](#ios-and-ipados)).
- **Windows**: run the *Build Windows* workflow on GitHub (`gh workflow run build-windows.yml`); the installer and `cueview-server.exe` are attached to the run.

On macOS the app asks for **Local Network** access on first launch. Without it, it can't find or reach devices, and connections fail with "No route to host". Turn it on in System Settings › Privacy & Security › Local Network.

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

### iOS and iPadOS

The iOS app (iPhone and iPad) is a **client only**: it connects to a Theater Show View server (enter its address) and never talks to QLab, Eos or TheatreMix itself. So it needs no Bonjour or multicast entitlement, only the Local Network permission, which it asks for on first launch.

`scripts/build-ios.sh` builds it and installs it on a connected, paired iPad or iPhone. It signs with the team of the Apple Development certificate in your keychain; Xcode must be signed in to that account. `npm run tauri ios dev` runs it in the simulator.

### Android

`scripts/build-android.sh` builds the Android app (the same client as iOS) and installs it on a connected phone or running emulator; `--bundle` builds the Play Store bundle. Setup and Play Store steps: `docs/android.md`.

### App Store

`docs/app-store.md` holds the App Store listing text, review notes and checklist; `docs/privacy.md` is the privacy policy. The iOS app ships a privacy manifest (`src-tauri/gen/apple/PrivacyInfo.xcprivacy`) and the licenses of the libraries it's built with (`static/licenses.txt`, shown under Settings ▸ About). Re-run `python3 scripts/licenses.py` after changing dependencies.

## License

Theater Show View is licensed under the **GNU General Public License v3.0 or later** (see `LICENSE`).

The original Electron code in `legacy/` remains under its upstream license (`LICENSE-upstream-GPLv2`).
