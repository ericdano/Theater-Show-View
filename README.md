# Theater Show View

A dashboard for everything in your show: a Rust program, built with [Tauri 2](https://tauri.app), for macOS, Windows and iOS.

Theater Show View is inspired by [Cue View](https://github.com/stagehacks/Cue-View) (Electron).

The voice chat in [Talk](#talk) is based on [Mumble](https://www.mumble.info), the free, open-source voice chat software by The Mumble Developers (see [License](#license)).

Copyright © 2027 Eric Dannewitz. If you find it useful, you can [buy me a coffee](https://buymeacoffee.com/ericdannewitz).

## Download

Mac (Apple silicon and Intel, notarized) and Windows installers, plus the headless server, are on the [latest release](https://github.com/ericdano/Theater-Show-View/releases/latest). Help: [Theater Show View support](https://ericdano.github.io/Theater-Show-View-support/).

**iPad and iPhone:** [Theater Show View on the App Store](https://apps.apple.com/us/app/theater-show-view/id6842812820). It connects to a Theater Show View server (the Mac or Windows app with *Act as a Theater Show View server* turned on in Settings, or `theatershowview-server`) so the crew can watch cues, Deck Crew notes, the script, cameras and what's playing from anywhere in the building. The stage manager can edit notes and mark the script from it with the edit passcode.

## What it does today

- **QLab 4 & 5**: workspaces (with passcodes), cue lists, groups, playhead, running cues with elapsed and remaining time, colors, cue notes.
- **ETC Eos**: every cue list, active and pending cue, times, follow/hang, mark/block/assert flags, cue notes.
- **TheatreMix**: show name and each cue as it fires (number, text, colour), with a list of what fired this session. See [TheatreMix](#theatremix).
- **Music**: what Apple Music is playing on the show computer (on Windows, any player): title, artist and time left, for preshow and intermission music. See [Music](#music).
- **Cameras**: live video from RTSP cameras (H.264), or from USB webcams plugged into the server computer (Mac or Windows), relayed by the server to every app that wants it, with a fraction of a second of delay. See [Cameras](#cameras).
- **Audio**: a feed from the booth (or any audio input on the server computer, Mac or Windows) for the crew to listen to: on its own in a Listen panel, with a camera's picture, and in TheaterTalk so phones hear it with the screen locked. See [Audio](#audio).
- **Talk**: the show's intercom, built into the server. Push-to-talk channels for the crew (Stage Manager, Lighting, Sound, Deck, Fly to start with) in every Theater Show View app (Mac, Windows, iPhone, iPad, Android), in [TheaterTalk](#talk), and in any Mumble app: an all call for the stage manager, listening to more than one channel, a call light that flashes someone's screen, a talk key that works with QLab or Eos in front, and a Talk panel for Stage view. See [Talk](#talk).
- **TV screens**: any web browser, such as a Raspberry Pi or a Linux stick PC behind a TV, shows a Stage view board from the server full screen, watch-only. Boards are arranged in the Mac or Windows app and saved on the server by name. See [TV screens](#tv-screens).
- **Script**: import the script (PDF or Word) on the computer, mark it with QLab, Eos and TheatreMix cues, and it follows the show as cues fire, or as one app follows it line by line. See [Script](#script).
- **Menus and text size**: on Mac and Windows, the File menu has New, Open, Save and Save As for shows and Import Script; the View menu goes to the script, Stage view and Deck Crew notes, follows the script, and makes text bigger or smaller (⌘+ and ⌘−, Ctrl on Windows). Text size is also in Settings ▸ On this device, on every app, including the iPad.
- **Show files**: everything for one show (devices, cameras, TV screen boards, Deck Crew notes, the script with its cues, and the talk channels) in one `.theatershow` file to keep, back up, or open on another computer. See [Show files](#show-files).
- **Connections that recover on their own.** Each device has its own connection with a heartbeat. If the device drops or stops answering, Theater Show View notices, shows why, and keeps retrying. The wait between tries starts at 0.5 s and grows to at most 10 s.
- **Discovery when you ask for it**: *Scan for devices* listens for QLab's Bonjour announcements and sweeps each local subnet for QLab (TCP 53000), Eos (TCP 3037) and TheatreMix (UDP 32000). Nothing scans in the background. Link-local 169.254.x.x networks are included.
- **Deck Crew notes**: notes attached to cues (see below), or to Deck Crew cues in the script that no device runs (a scene shift, a fly cue), with a full-screen *Stage view* for crew.
  - **Timed notes (QLab)**: a note can go up a set time into its cue (say 1:23 into a song). While the cue runs, the timed note is *Up next* with a countdown; when QLab's elapsed time passes it, it goes up. Several notes can share a cue.
  - **Load from CSV** (Mac and Windows): one note per row, `App type, Cue number, Time into the cue, Note`, e.g. `QLab,5,1:23,Fly in the drop` or `EOS,10,,Curtain needs to go fast!`. App type is QLab, EOS (or ETC, Ion, Gio) or TheatreMix; the time is for QLab and may be blank; a header row is fine. Cues are matched by number (Eos `1/10` names the list), and a preview shows what matched before anything loads. See [docs/stage-crew-notes-example.csv](docs/stage-crew-notes-example.csv).
- **Stage view**: a board of panels crew arrange for themselves. Notes are kept in one place:
  - **Now & next** (one per device): what's running with time left, the cue on standby and the cues after it. Cues only.
  - **Cue list** (one per device): read-only, following the cue on standby.
  - **Camera**: live video from one camera. The picture keeps its shape, fitted inside the panel; *Fit* (in Arrange) sizes the panel to the picture.
  - **Script**: the show's script, kept at the last cue that fired (offered once there is a script).
  - **Deck Crew notes**: the notes of every device together, and of the script's Deck Crew cues. *Now & next* shows a card per device, plus one for the Deck Crew cues, with the note in effect and the next note (flagged *Get ready* when crew must act before the GO); *Every note* lists them all, grouped by show. In Arrange mode, choose which devices it covers (all by default, including ones added later) and whether it shows the Deck Crew cues.

  On a phone, panels stack full width in one scrolling column (Arrange moves them with ↑ ↓), and the device list opens over the page from the » button on the slim strip at the left.

  Press **Arrange** to move panels (drag the title bar, or arrow keys), resize them (drag the right edge, the bottom edge or the ◢ corner, or Shift+arrows), add and remove them, or switch what a panel shows. Text scales with each panel. The arrangement is saved on each crew device. Until someone arranges it, there's a Now & next panel per device across the top and Deck Crew notes across the bottom.

## Theater Show View server

One computer talks to the show devices, and every other Theater Show View app connects to it:

```text
 lighting / show network (10.98.1.x)          general network (10.98.10.x)
 ┌──────┐ ┌──────────┐                          ┌──────────┐ ┌──────────┐
 │ QLab │ │ Eos      │                          │ SM laptop│ │ crew iPad│ …
 └──┬───┘ └────┬─────┘                          └────┬─────┘ └────┬─────┘
    └──── one connection each ────┐       ┌──── port 47100 ───────┘
                              ┌───┴───────┴───┐
                              │ Theater Show View      │
                              │ server        │
                              └───────────────┘
```

- **Each console and QLab machine is contacted once**, however many apps are watching.
- **Apps connect by the server's IP address** on TCP port 47100. Nothing relies on broadcast or Bonjour, so apps can sit on other routed subnets. Only that one port needs to be allowed through, plus UDP 47100 if crew watch [cameras](#cameras), and TCP and UDP 64738 for [talk](#talk).
- **Scans (Bonjour and the subnet sweep) can be limited to chosen networks**, such as `10.98.1.0/24`, so that traffic stays on the show network. A server with two network ports can also accept apps on just one of them.
- **Notes live on the server**, so every iPad shows the same notes, and edits appear everywhere instantly.
- **Two passcodes**: a *view* passcode for crew devices (watch only) and an *edit* passcode for SM/operators (notes and devices).
- **Apps reconnect by themselves** if the server restarts or the network drops.

Two ways to run a server:

1. **Any Theater Show View desktop app**: open Settings ▸ *Act as a Theater Show View server*.
2. **Headless** (rack Mac mini, Windows PC, Raspberry Pi):

   ```sh
   THEATERSHOWVIEW_EDIT_PASSCODE=… THEATERSHOWVIEW_VIEW_PASSCODE=… \
     theatershowview-server --data-dir /srv/cueview --network 10.98.1.0/24 \
       --show /srv/shows/Chicago.theatershow
   ```

   `theatershowview-server --help` lists every option. `--show` runs a [show file](#show-files). Add devices from any app connected with the edit passcode.

**Apps start in server mode by default.** On first launch the app asks for the server's address and passcode, and lists the servers it finds on the network (from 3.0.1: servers announce themselves with Bonjour, and the app also tries the usual port on nearby addresses), so usually you just tap one. Using a device on its own, talking to QLab and the consoles directly, is a deliberate switch: on that first screen, or later in Settings. This means a crew device left at its defaults never contacts a show device itself. A saved choice is kept.

Traffic is not encrypted, so use it on show networks you control.

## Show files

A show file (`.theatershow`) holds everything for one show: the devices (with their groups and settings), the cameras, the TV screen boards, every Deck Crew note, the script with its cues, and the talk channels.

- **On a Mac or Windows computer running the show**, use the **Show** box at the top of the device list: **New Show…**, **Open Show…** (⌘O), **Save Show** (⌘S) and **Save Show As…** (⇧⌘S). On Windows, use Ctrl. A dot after the show's name means there are changes not saved to the file yet.
- **Nothing is lost if you forget to save.** Every change is also kept on the computer as it happens, and the app opens where it left off. The show file is the copy you keep.
- **Passwords are your choice.** If the show has camera passwords or QLab passcodes, Save Show As… asks whether to put them in the file. Left out, they stay on this computer, and opening the show here again keeps them.
- **New Show** can keep the devices and cameras you have, for the next show in the same theater, or start empty.
- **Apps connected with the edit passcode**, such as the stage manager's iPad, can press **Save** to save the show to the server's file. Opening and starting shows happens on the server computer. Apps connected while a show is opened reconnect by themselves.
- **Headless server**: `--show /srv/shows/Chicago.theatershow` runs that show. The server opens it at every start and saves it after every change, so the file is always current. If the file doesn't exist yet, it's created without passwords, which stay in the server's data folder. A file saved with passwords keeps them.

## Script

Import the show's script and mark it with cues, and the script follows the show: when a marked cue fires, its place in the script is highlighted and scrolled into view, on every connected app and in the Stage view **Script** panel.

- **Import** (Mac or Windows computer running the show): **Script** in the device list, then **Import a script…**. PDF and Word (.docx) files work; a scanned PDF (pictures of pages) doesn't. The script is read into lines (scene and song headings, speeches with their speaker, lyrics, stage directions), not shown as pages.
- **Check the script** opens before anything is saved. Fix the title, rename speakers (giving one the name of another merges them), change a line's type, speaker or text, or delete a line. Missing or repeated song numbers are flagged. **Edit script…** reopens it later.
- **Import again…** brings in a corrected script. Cues move to the same lines in the new one; any whose line is gone are listed.
- **Mark cues** (the computer, or an app with the edit passcode, such as the stage manager's iPad): click a word to place a **Deck Crew note** there. First choose what it links to: **＋ QLab**, **＋ Lightboard**, **＋ TheatreMix** or **＋ Deck Crew**. For a device, pick its cue: QLab and Eos cues come from their cue lists. TheatreMix doesn't share its cue list, so type the cue number; cues it has fired are suggested. The cue is placed in the script there, and the note goes on that cue, so it goes up when the cue fires. The note is optional: leave it empty to place just the cue. **Called as** sets the label shown, such as LX, SQ, VX or TM. Click a cue to change, move or remove it, or to add more notes to it. Cues with a note show ✎.
- **＋ Deck Crew** makes a **Deck Crew cue**: a cue the crew take from the script, with no device behind it (a scene shift, a fly cue). Pick the crew (A, B…), give it a number; what happens defaults to the note's title.
- **Deck Crews**: a show has crews A to D to start, each with a name ("SL deck", "Fly rail") and a colour. Change them with **Deck Crews…** while marking cues; add more crews there. Each crew's cues show in its colour in the script, and each crew gets its own card in Stage view's Deck Crew notes panel. A panel (or a TV screen's board) can show only some crews: choose them under **Devices** in Arrange.
- **Mark up a script before importing it**: type cue tags into the Word file (or Google Docs, Pages, or a PDF made from them), and they become cues and notes on import. See [Cue tags](#cue-tags). Its notes go up when the show reaches that line, from the script follower or a marked cue firing, and the next crew cue is on standby, so *Get ready* and *Up next* work as for device cues. In Stage view they get their own card in the Deck Crew notes panel. Removing a Deck Crew cue removes its notes.
- **Follow the script**: one app at a time (any app, view-only ones included) moves through the script line by line, and every app and the Stage view Script panel show that line. Use the ↓ and ↑ keys, a presentation clicker, the ▲ ▼ buttons, or tap a line. Choose the keys in **Settings ▸ On this device**. When a marked cue fires, the line moves to it. Another app can take over; an app that disconnects lets go.
- **Scroll with the show**, **Find** and a speaker filter (fades everyone else's lines) are on the bar above the script. The cue on standby in QLab or Eos is tinted. **Stage view** and **Notes** are at the top, as in the device views. **A− / A+** make the script's text bigger or smaller on this device.

How to get a script ready, and what reads well: [docs/preparing-scripts.md](docs/preparing-scripts.md). An example: [docs/examples/](docs/examples/).

## Deck Crew notes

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

### Deck Crew cues in the script

Not every crew cue is a lighting, sound or TheatreMix cue. A scene shift or a fly cue called by the stage manager can be a **Deck Crew cue** in the [script](#script), with no device behind it:

1. In the script, press **Mark cues** and click the word where the cue is called.
2. Choose **＋ Deck Crew** and pick the crew. Give it a number (3, A, Shift 2…), which counts up from the crew's last one, and write its Deck Crew note ("SL wagon off").
3. Add more notes later: click the cue, then **＋ Another Deck Crew note**.

The script's line drives these cues: the script follower stepping through, or a marked QLab, Eos or TheatreMix cue firing. When the line reaches a Deck Crew cue, its notes go up. The next one is on standby, so *Up next* and *Get ready* (for notes marked before the GO) work as for device cues, and jumping back in rehearsal goes back to the right note. In the script, the Deck Crew cue in effect shows green and the next one has the standby ring. Removing a Deck Crew cue removes its notes. They're saved with the script, in show files. Each crew's card follows its own cues: crew A's note stays up until crew A's next cue.

### Cue tags

A stage manager can mark up the script before tech, in Word, Google Docs or Pages, by typing a tag in curly braces where each cue is called. On import, the tags are taken out of the text and become cues and notes in the script:

| Tag | Cue |
|---|---|
| `{LX 12}` | Lightboard (Eos) cue 12 |
| `{SQ 4}` | QLab cue 4 |
| `{VX 2}` | QLab cue 2, called as a video cue |
| `{TM 14}` | TheatreMix cue 14 |
| `{DA 3}` | Deck Crew A's cue 3 (`DB`, `DC`… for crews B, C…) |

Add a Deck Crew note after a colon, the title first and the note after `|`:

```
AMOS: She lied to me. {LX 12} She told me he was a burglar.
ROXIE: {SQ 4 standby: Slap | Mic off before the GO} Fred Casely?
(The wagon rolls off.) {DA 3: Scene change | Bring out the tables}
```

- `standby` after the number flags the note *before the GO*.
- Put a tag after the speaker's name, not before it, so the speaker is still read.
- A tag on a line of its own goes with the next line.
- Device cues are linked by number to the connected QLab, lightboard or TheatreMix. One whose device isn't connected (or has no such cue) is placed dimmed, by number: click it while marking cues to link it, and its note goes with it.
- **Import again…** adds only the tags that aren't in the script yet.
- Anything else in curly braces stays in the text.

**Export to Word…** (at the top of the script) goes the other way: it saves the script as a Word file with a tag at every cue already marked, and each cue's Deck Crew note in its tag. Mark it up away from the theatre (Word, Google Docs or Pages), then **Import again…**: cues already in the script aren't added twice, and the new tags become cues. The file is laid out the way the importer reads best (speakers in bold, directions in italics, side-by-side lines as a two-column table), so it imports as the same script even if it began as a PDF. A tag holds one note, so a cue with several notes exports the first; the rest stay in the show.

### Saving and loading notes

Use **Save notes…** and **Load notes…** at the top of the notes panel. Notes are saved per show (QLab workspace or Eos show file) to a `.cuenotes` file, which you can keep with the show files or copy to another Theater Show View server.

When loading, choose **Replace** to swap out the show's current notes, or **Add** to merge them in. Loaded notes are matched to cues by cue ID first and by cue number second, so a file still works with a copy of the workspace. Theater Show View reports any notes it couldn't match. Loading needs edit access; saving needs only view access.

Notes added or edited on iPads and iPhones are stored by the server (the computer sharing its devices, or `theatershowview-server`), together with everyone else's, and saved there as they change. To back up or move **every** show's notes at once, use **Settings ▸ Deck Crew notes ▸ Save all notes…** and **Load all notes…**. Each show's notes go back to that show; notes for a show that isn't connected yet wait until it connects.

## Demo show

**Try the demo** on the connect screen (or **Settings ▸ Demo show**) runs a simulated QLab workspace and Eos console inside the app, on the loopback interface, with a short scripted show and Deck Crew notes. It uses the normal device connections, so everything works as with real equipment, but nothing touches the network and nothing is saved. It's there for App Review and for trying the app; see `crates/core/src/demo.rs`.

## Music

Crew can see what's playing for preshow, intermission and bows: the track, the artist and the time left, with a progress bar. In Stage view or on a TV screen, they can see "Last song before places, 1:42 left".

1. In the device list, **＋** (add a device) ▸ **Music on the show computer**.
2. In Stage view, **Arrange ▸ ＋ Add panel ▸ Music ▸ Now playing**. A new Stage view board gets one automatically.

- **The music has to play on the show computer**: the Mac or Windows computer running Theater Show View (the app, or `theatershowview-server`). Apps and TV screens connected to it all see it.
- **Mac**: Apple Music (iTunes on Macs older than macOS 10.15). The first time, macOS asks whether Theater Show View may control Music: choose **OK**. To change your mind, use **System Settings ▸ Privacy & Security ▸ Automation**. For the headless server, the question is asked for the program that starts it (Terminal, for example). Theater Show View never opens Music: when Music is closed, the panel says so.
- **Windows**: whatever Windows lists as playing (the player in the volume pop-up): the Apple Music app, iTunes, Spotify, and most others. No permission is needed.
- **Read-only**, like everything else: Theater Show View never plays, pauses or skips.
- Turn it off with **Turn off** at the top of its view, or remove it from the device list.



Theater Show View uses TheatreMix's OSC API (UDP port 32000, nothing to turn on). It only listens: it never fires, moves or edits cues.

TheatreMix reports cues as they fire, and nothing else. So Theater Show View shows:
- the cue that fired last, large, with its text, colour and how long ago;
- every cue fired this session, latest first;
- Deck Crew notes, attached by cue number. You can add a note at any cue number, even one that hasn't fired yet (*Add a Deck Crew note at cue …*). Like QLab and Eos notes, a note stays up until the next note's cue fires, and *Up next* shows the next note after the last cue.

TheatreMix doesn't report its cue list, the next cue, DCA assignments or mutes, so Theater Show View can't show them. After connecting, it doesn't know the current cue until the next GO.

TheatreMix sends cue events to at most **five** programs. Crew devices should connect through a Theater Show View server, which uses one of the five for everyone. If TheatreMix refuses, Theater Show View says so and keeps retrying.

## Cameras

Add an RTSP camera under **Cameras** in the device list (＋, edit passcode): a name and its `rtsp://` address, with a user name and password if the camera needs them. Crew then put it on their Stage view with **Arrange ▸ Add panel**, and ▶ next to a camera previews it.

- **The server connects to each camera once, and only while someone is watching** (and for 15 seconds after the last viewer leaves). It sends the video to each watching app over WebRTC, without re-encoding it.
- **The camera must send H.264.** H.265 isn't supported: switch the camera's stream to H.264. A camera's lower-resolution second stream is a good choice for iPads.
- **The picture starts at the camera's next key frame.** A key frame (I-frame) interval of 1–2 seconds makes it start quickly.
- **Video goes over UDP**, on the server's port number (47100 by default). Between routed networks, allow UDP 47100 to the server as well as TCP.
- **Each watching app gets its own copy**, so ten iPads on a 2 Mbps stream use about 20 Mbps of Wi-Fi.
- **The camera password stays on the server.** Apps see the camera's address without it.
- Cameras' own sound isn't relayed. To hear the stage with a camera, pair the camera with an [audio source](#audio) (the camera's ✎ form ▸ **Sound**).

### USB cameras

A webcam plugged into the computer running the show (a Logitech C920, say) can be a show camera too. In the ＋ form choose **USB**, pick the camera, and choose 1080p or 720p.

- **It works when the show runs on a Mac or Windows computer**: the server, or a desktop app on its own or in server mode. The Linux server can't use USB cameras.
- **The computer encodes the picture to H.264**, with the Mac's VideoToolbox or Windows' own encoder, only while someone watches. About 4 Mbps at 1080p, 2 Mbps at 720p, for each watching app.
- **The picture starts at once**: the camera makes a key frame whenever someone starts watching.
- **The Mac asks for camera access the first time** (System Settings ▸ Privacy & Security ▸ Camera). For the server, the question names the app that started it, such as Terminal.
- **One app at a time can use a webcam.** Close video-call apps using it first.
- Unplugging the camera shows "That camera isn't plugged in"; plug it into the same port and it carries on.

The app's own server mode (*Act as a Theater Show View server*) relays cameras the same way, and a desktop app on its own can show cameras too.

## Audio

Send a feed from the booth (an aux or matrix send from the sound desk into an audio interface on the server computer, say) to the crew. Add it under **Audio** in the device list (＋, edit passcode): a name, the input, which of its channels (one, or all mixed), and the quality. 🎧 next to a source listens to it.

- **Listen panels**: crew add one to Stage view with **Arrange ▸ Add panel ▸ Listen**. Browsers play sound only after a tap, so the panel starts with ▶; it has a level meter and a volume control.
- **With a camera**: in a camera's ✎ form, choose **Sound**. Its Stage view panel then gets a 🔇/🔊 button; sound starts off.
- **TV screens** play Listen panels and camera sound by themselves (`linux-tv.sh` sets up the browser to allow it).
- **TheaterTalk**: tick **Also send it into TheaterTalk** and give the TheaterTalk server's address and a channel (make the channel on that server first). The source joins the channel as a user with its own name, so anyone in the channel hears it in the TheaterTalk app, **even with the phone locked**, or in any Mumble app. The server's certificate is trusted the first time it connects; if it changes later, set the server again.
- **An app's sound, with nothing extra to install**: choose an app under **Apps** in the input list, such as QLab or Music, to send what it plays while it keeps playing to its speakers as usual. The list has QLab, Music and Spotify, and any other app playing sound at the time. The app's own volume control sets the level sent (the computer's volume doesn't). It works while the app is open, and needs macOS 14.2 or later (the Mac asks once to allow recording system audio: System Settings ▸ Privacy & Security ▸ Screen & System Audio Recording) or Windows 10 version 2004 or later (on Windows the apps are Apple Music, iTunes and Spotify, plus whatever is playing).
- **Everything on an output (Windows)**: **Outputs ▸ Everything playing on …** sends all the sound going to those speakers or that interface.
- **A talk channel**: under **Talk channels** in the input list, so TV screens and Listen panels hear what's said in that [talk](#talk) channel. The server joins the channel as a muted listener.
- **Test tone**: a beep, under **Test** in the input list, to check listening works backstage without the sound desk.

How it works:

- **The server encodes each source once to Opus** (48 kHz, mono) and sends it over WebRTC, on the same UDP port as cameras. 24 kbit/s is plenty for speech; 64–96 kbit/s for music. Each listener gets its own copy: with packet overhead, 30 listeners on the 40 kbit/s show relay setting use about 2 Mbit/s.
- **A fraction of a second behind** the desk, close enough to follow the show.
- **It captures only while someone listens** (and for 15 seconds after), or all the time when it feeds TheaterTalk.
- **Mac and Windows only.** The Mac asks for microphone access the first time (System Settings ▸ Privacy & Security ▸ Microphone); for `theatershowview-server` the question names the app that started it, such as Terminal. On Windows, allow desktop apps to use the microphone in Settings ▸ Privacy.
- **Listening is one-way.** Talking back is what [Talk](#talk) is for.

## Talk

The show's intercom, built into the Theater Show View server: push-to-talk channels for the crew, with nothing else to install or run.

- **It runs while the server shares** (the desktop app's Settings ▸ Share, or the headless server), on TCP and UDP port **64738**, Mumble's. Turn it off or change the port in Settings ▸ Share, or with `--no-talk` and `--talk-port` on the headless server.
- **Anyone with the view passcode can talk.** The edit passcode works too. Managing talk needs the edit passcode: under **Talk** in the device list, add, rename and remove channels, and mute or remove people.
- **Channels**: a new show starts with Stage Manager, Lighting, Sound, Deck and Fly, under one top channel named after the server. Every app's device list shows the channels, who is in each, and who is talking. **The show file keeps the channels**, so opening a show brings its own; a show from before talk keeps the ones you have.
- **In every app**: type **Your name** (others then see "Eric (Booth)": your name and the device's), **Join talk**, then hold **Hold to talk**. Click a channel to move to it. Mute stops sending, Deafen stops hearing, and the channel has text messages. The device asks for microphone access the first time; without a microphone you can still listen.
- **Listen to more than one channel**: the 👂 beside a channel hears it as well as your own (the sound operator listening to Stage Manager while in Sound, say).
- **All call**: with the edit passcode, **Hold for all call** talks to every channel at once.
- **Call light**: the 💡 beside someone on talk (in the device list, or in the Talk panel) flashes their screen until they click it (and bounces the app's icon on a Mac). Phones also buzz, even on silent, and light up when locked: an alert on the lock-screen talk panel (iPhone) or a notification (Android). TheaterTalk shows it as a message; a "💡 Call light" message from TheaterTalk flashes Theater Show View.
- **Talk keys on the Mac and Windows**: hold the talk key while the app is in front (` to start with), or set a **talk key anywhere** in Settings ▸ On this device, which works while QLab, Eos or any other app is in front. The app keeps that key, so choose one you don't type, such as F13 or ⌥` (Alt+` on Windows). A foot pedal that types a key works too. Letting go of the window always stops talking.
- **On iPhone and iPad**: talk keeps going with the screen locked. The lock screen and the Dynamic Island (iOS 17 and later) show the channel and who is talking, with Talk, Mute and Deafen buttons.
- **On Android** (9 and later): talk keeps going with the screen off, with Talk, Mute and Deafen in its notification.
- **Stage view**: a **Talk** panel shows who is on each channel, lit while they talk, with a big button to hold to talk.
- **TheaterTalk** (iPhone and Android, in testing) is the talk-only app, with talk and texting for crew who don't need to see the show. It finds the server on the network by itself (Bonjour). Any Mumble app works too: add the server's address, port 64738, with the view passcode as the server password.
- **TV screens** can't talk, but show who is talking in a Talk panel, and can listen: make an audio source from a talk channel (see [Audio](#audio)) and add a Listen panel for it to the board.
- **The server's certificate is kept** (in the data folder), so phones that trusted it once keep trusting it. Theater Show View apps trust it without asking.
- **Push-to-talk only** in Theater Show View: no open microphones.

## TV screens

A TV screen is a web browser showing one Stage view board from the server, full screen and watch-only. It's usually a Raspberry Pi or another small Linux computer behind a TV, but any computer, or a smart TV's own browser, works too. Nothing needs installing on the server: it serves the page itself.

1. **Make a board.** In the Mac or Windows app (the server itself, or one connected to it with the edit passcode), open Stage view and arrange it: panels, sizes, colours and text size, exactly as on an iPad. Then **TV screens ▸ Save as a new board** and give it a name, such as *Backstage TV*.
2. **Point a browser at it.** **TV screens ▸ Copy address** gives the board's address, for example `http://10.98.1.5:47100/?board=Backstage%20TV`. If the server has a view passcode, add `&passcode=…` with the view passcode. `http://<server>:47100/` on its own lists the boards to choose from.
3. **Change it any time.** **TV screens ▸ Open** shows a board in your Stage view. Change it, and an **Update TV “…”** button appears at the top of Stage view: press it and every TV showing that board follows straight away. **TV screens ▸ Update** next to any board sends what is on your screen to it without opening it first.

- **Watch-only.** A TV screen has no controls and never changes anything, whatever passcode it uses.
- **Unattended.** If the server restarts or the network drops, the screen keeps the board up with a notice, and reconnects by itself.
- **Shape.** TVs are wide (16:9). Arrange the board in a wide window for the closest match: panel positions scale with the screen.
- **Camera panels** work on TV screens too. They need UDP 47100, like the apps (see [Cameras](#cameras)).
- **In the server's list of apps**, each TV appears as *TV: Backstage TV*. Add `&name=…` to the address to name it yourself.

### Raspberry Pi and other small Linux computers

A Raspberry Pi 4 or 5 (2 GB or more) makes a good TV screen. So does almost any small computer that runs Debian, Ubuntu or Armbian: ARM boards such as the Rock Pi 4 or 5, Orange Pi 5 or Libre Computer boards, and x86 sticks and mini PCs such as the ASUS VivoStick or an old Intel NUC. Choose one with 2 GB of memory or more; for camera panels at 1080p, a Raspberry Pi 5, an RK3588 board (Rock 5, Orange Pi 5) or an Intel/AMD machine keeps up best.

1. Install the system, without a desktop if you can:
   - **Raspberry Pi:** **Raspberry Pi OS Lite (64-bit)** with Raspberry Pi Imager. In its settings, set a user name and password, the Wi-Fi network (or use Ethernet), and turn on SSH.
   - **Other ARM boards:** the board's **Armbian** image (the minimal or CLI one), or the maker's Debian or Ubuntu image.
   - **x86 sticks and mini PCs:** **Debian** (untick the desktop when installing) or **Ubuntu Server**. A machine that already runs a desktop works too: the script stops the desktop starting at power-on (`sudo systemctl set-default graphical.target` brings it back).
2. Sign in (or `ssh` in), and run:

   ```sh
   curl -fsSLO https://raw.githubusercontent.com/ericdano/Theater-Show-View/main/scripts/linux-tv.sh
   sh linux-tv.sh "http://10.98.1.5:47100/?board=Backstage%20TV"
   sudo reboot
   ```

From then on the computer starts straight into the board, with no desktop, and restarts the browser if it ever closes. Sleep and screen blanking are off. The address is kept in `theatershowview.txt`:

- On a **Raspberry Pi**, it's on the **SD card's boot partition**. To show a different board or server, put the card in any computer, edit that file, and put it back.
- Elsewhere it's `/etc/theatershowview.txt`. Edit it over `ssh`, or run the script again with the new address, then restart.

On Ubuntu, Chromium comes as a snap, which the script installs. (`raspberry-pi-tv.sh`, from earlier instructions, still works: it runs `linux-tv.sh`.)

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
cargo run -p theatershowview-server -- --help
cargo run -p cueview-core --example probe -- qlab 127.0.0.1 10   # connect and print what arrives
cargo run -p cueview-core --example probe -- scan                # one discovery sweep
cargo run -p cueview-core --example probe -- remote 127.0.0.1:47100 PASSCODE
```

Set `RUST_LOG=cueview_core=trace` to log every OSC message sent and received.

### Test builds

- **macOS**: `scripts/build-mac.sh` builds a universal app (Apple silicon and Intel) plus `theatershowview-server`, in `target/universal-apple-darwin/release/bundle/dmg/`.
- **Windows**: run the *Build Windows* workflow on GitHub (`gh workflow run build-windows.yml`); the installer and `theatershowview-server.exe` are attached to the run.

On macOS the app asks for **Local Network** access on first launch. Without it, it can't find or reach devices, and connections fail with "No route to host". Turn it on in System Settings › Privacy & Security › Local Network.

### Layout

| Path | What |
| --- | --- |
| `crates/core/src/device.rs` | Connection lifecycle, reconnects, device manager |
| `crates/core/src/qlab.rs`, `eos.rs` | Protocol logic (no sockets, no UI; unit-tested) |
| `crates/core/src/notes.rs` | Which note is in effect, next-note preview, storage |
| `crates/core/src/discovery.rs`, `net.rs` | Bonjour + subnet sweep, network limits |
| `crates/core/src/server.rs`, `client.rs` | Sharing with other apps; connecting to a server |
| `crates/core/src/video.rs` | Cameras: RTSP in, WebRTC out |
| `crates/core/src/boards.rs`, `web.rs` | TV screens: boards saved by name; the pages the server serves |
| `crates/core/src/usbcam/` | USB cameras: capture and H.264 encoding (Mac, Windows) |
| `crates/core/src/audio/` | Audio sources: capture, Opus encoding, sending into TheaterTalk (Mac, Windows) |
| `crates/core/src/intercom.rs` | Talk: the Mumble server that runs with sharing |
| `crates/core/src/talkclient/` | Talk from the Mac and Windows app: connection, microphone and speakers |
| `crates/mumble-core/` | Mumble protocol client from TheaterTalk (BSD 3-Clause, see its `LICENSE` and `proto/LICENSE.mumble`) |
| `crates/mumble-server/`, `crates/mumble-audio/` | The Mumble server, and Opus, jitter buffer, mixer and push-to-talk, from TheaterTalk (BSD 3-Clause) |
| `src/lib/Kiosk.svelte`, `kiosk.ts` | TV screens: a browser connected straight to the server |
| `scripts/linux-tv.sh` | Sets up a Raspberry Pi or other small Linux computer as a TV screen (`raspberry-pi-tv.sh` runs it) |
| `crates/core/src/osc.rs` | SLIP framing for OSC over TCP |
| `crates/server/` | Headless `theatershowview-server` |
| `src-tauri/src/lib.rs` | App host: settings, standalone / client mode |
| `src/lib/` | Svelte UI: sidebar, cue table, notes panel, stage view |

### iPad, iPhone and Android

The iPad and iPhone app is on the [App Store](https://apps.apple.com/us/app/theater-show-view/id6842812820). The iPad, iPhone and Android apps are clients of a Theater Show View server: they connect to one by its address and never talk to QLab, Eos or TheatreMix themselves. They are built from the same code, plus store packaging kept in a separate private repository. Support and privacy policy: https://ericdano.github.io/Theater-Show-View-support/

## License

Theater Show View is licensed under the **GNU General Public License v3.0 or later** (see `LICENSE`).

### Mumble

The voice chat in Talk is based on [Mumble](https://www.mumble.info), the free, open-source voice chat software by The Mumble Developers ([github.com/mumble-voip/mumble](https://github.com/mumble-voip/mumble)). It comes by way of TheaterTalk's crates, `crates/mumble-core`, `crates/mumble-server` and `crates/mumble-audio`, which are under the BSD 3-Clause licence (their `LICENSE`). From Mumble they use:

- the protocol definitions (`crates/mumble-core/proto/`), from the Mumble source tree;
- code ported from Mumble's desktop client: the OCB2-AES128 voice encryption (`CryptStateOCB2.cpp`) and its tests, the varint packet encoding, and fitting audio to the server's bandwidth limit.

Mumble version: Talk speaks the Mumble 1.5 protocol; Mumble apps 1.4 and later can join. The protocol definitions and ported code come from Mumble's source, last checked against the 1.7 development branch in December 2026.

Mumble is under the BSD 3-Clause licence; its notice is in `crates/mumble-core/proto/LICENSE.mumble`, and the apps show it under Settings ▸ About ▸ Open-source licenses. Theater Show View is not affiliated with or endorsed by the Mumble project.
