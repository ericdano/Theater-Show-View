# Preparing a script for Theater Show View

Theater Show View can import a script as a PDF or Word (.docx) file. It works out
who speaks each line, what is sung, what is a stage direction, and where acts,
scenes and songs begin. You can then mark cues on the script.

Most scripts import well as they are. These guidelines make the import cleaner and
leave less to fix by hand afterwards. Each one comes from a real problem found
while testing.

## Before you start

- **Use a text file, not a scan.** Open the PDF and try to select a word. If you
  can't, the PDF is a picture of the pages, and Theater Show View can't read it.
  Ask for the original Word or PDF file, or export it again from the program that
  made it.
- **A Word file is best.** It keeps bold, italics and paragraphs exactly. A PDF
  exported from Word or Pages also works well.

## Speaker names

- **Put the name in bold, followed by a colon:** **Ruby:** on its own line, or
  at the start of the speech (**Walt:** It's late…).
- **Spell each name the same way every time.** "Pennywhistle" and "Penny
  Whistle", "Judge" and "The Judge", or "MC" and "Master of Ceremonies" become two separate
  characters. They can be merged after import, but fixing them in the script is
  quicker.
- **Name several speakers with commas and "and":** **Ivy, Rose and Pearl:**.
  Theater Show View lists each person separately as well as the group.
- **Keep a note about delivery short, in italics and in parentheses:**
  **Ruby** *(to Felix)***:**. A long note belongs on its own line, as a stage
  direction.
- **Don't let a name run onto a second line.** Shorten it instead: write
  **Bakers:** once, then say who the bakers are in a stage direction.
- **"(cont'd)" after a name is fine.** **RUBY (CONT'D):** is read as Ruby.
- **Check the name on every speech.** A speech under the wrong name ends up under
  that character, and cues on it follow the wrong person.

## Lyrics, dialogue and stage directions

- **Lyrics in CAPITALS, spoken lines in normal case.** Theater Show View uses this
  to tell singing from speaking.
- **Stage directions in italics, in parentheses:** *(She shoots him.)* Either
  works on its own, but both together are best.
- **Lighting and scene changes in bold, centred, on their own line:**
  **Blackout:** or **Lighting shift, scene change:**. They become markers you can
  jump to.

## Acts, scenes and songs

Put each heading on its own line, written like this:

| Heading | Write it as |
|---|---|
| Act | **ACT ONE**, **Act Two**, **INTERMISSION** |
| Scene | **SCENE 3** (a number only; put the place on the next line) |
| Song | **Song #4 Three Days to the Fair** |
| Underscore or incidental music | **Underscore Song #8 Market Bells** |

Number every musical number, underscores included. The numbers make the song list
and let you jump straight to a number. Write the number with a # straight after
"Song". Put any note about staging after the title, in italics.

## Lines sung or spoken at the same time

Lines printed side by side (counterpoint, or two conversations at once) are the
hardest part of a script to read. Theater Show View handles two columns when:

- **The names of both columns are on one line above them,** each in bold and each
  ending in a colon (**All:** on the left, **Ruby:** on the right).
- **The columns line up:** the right-hand column starts at the same place on
  every line. In Word, use a two-column table with no borders instead of tabs or
  spaces.
- **There are only two columns.** For three or more parts, write them one after
  the other and add a stage direction such as *(sung at the same time as the
  above)*.

In Word, a section set to two page columns (Layout > Columns > Two) also works.
Word fills the left column first and then the right, so put a column break
(Layout > Breaks > Column) where the right-hand column starts. Without one,
Theater Show View guesses the split from the speaker names.

In a PDF, one side of a pair can be empty for a few lines (lyrics on the left
while the right-hand character listens). That's fine as long as the right-hand
lines still start at the same place.

Text that carries on across the full width of the page below a pair of columns
is taken as continuing the right-hand speaker.

## Page layout

- **Leave page numbers, running headers and footers out if you can,** or keep
  them short. They aren't part of the play.
- **Don't use spaces or tabs to place text on the page.** Use indents, centring
  or a table in Word instead.
- **Lines that belong together stay together.** In Word, end each line of a verse
  with a line break (Shift+Enter), or use paragraphs with no space between them.
  A blank line, or space between paragraphs, starts a new block, and each block
  is a place you can put a cue.
- **A title page and cover art are fine.** Pictures are skipped.

## Word files

- **Accept or reject tracked changes first.** Deleted text is left out, but
  inserted text is read as if accepted.
- **Comments, headers and footers are ignored.**
- **Styles count.** Bold, italics and centring set by a paragraph style work the
  same as formatting applied by hand.

## Cue tags

Cues and Deck Crew notes can be typed into the script before it's imported,
in curly braces where each cue is called: `{LX 12}` (lightboard), `{SQ 4}`
(QLab), `{VX 2}` (QLab video), `{TM 14}` (TheatreMix), `{DA 3}` (Deck Crew A's
cue 3). A note follows a colon: `{DA 3: Scene change | Bring out the tables}`.
Put tags after the speaker's name. The README's Cue tags section has the
details.

## After import

Theater Show View shows what it found: acts, scenes, songs, characters, and any
lines it wasn't sure about. Correct a speaker, join or split lines, and rename or
merge characters there. Cues stay attached to their lines when you correct the
text.
