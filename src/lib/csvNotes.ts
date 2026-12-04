// Stage Crew notes from a CSV file, one note per row:
//
//   App type, Cue number, Time into the cue, Note
//   QLab,     5,          1:23,              Fly in the drop
//   EOS,      10,         ,                  Curtain needs to go fast!
//
// App type: QLab, EOS (also ETC, Eos, Ion, Gio), TheatreMix. A header row, blank
// rows and rows whose first column isn't an app type are skipped. Commas in a
// note need the note in "double quotes" (as spreadsheets save it); if a note
// isn't quoted, columns after the fourth are joined back into it.
import { parseCueTime } from './cueTime';
import type { DeviceKind } from './types';

export interface CsvNote {
  /** Line in the file, from 1. */
  line: number;
  kind: DeviceKind;
  cue: string;
  /** Seconds into the cue, or null. */
  at: number | null;
  text: string;
}

export interface CsvProblem {
  line: number;
  text: string;
}

/** RFC 4180 CSV: quoted fields, "" inside quotes, CRLF or LF, a leading BOM. */
export function parseCsv(text: string): string[][] {
  return parseCsvLines(text).map((r) => r.cells);
}

/** Like `parseCsv`, with the file line each row starts on (a quoted field can span lines). */
export function parseCsvLines(text: string): { line: number; cells: string[] }[] {
  const rows: { line: number; cells: string[] }[] = [];
  let row: string[] = [];
  let line = 1;
  let start = 1;
  let field = '';
  let quoted = false;
  let i = text.charCodeAt(0) === 0xfeff ? 1 : 0;
  // Spreadsheets in some locales separate with semicolons: use whichever the first line has.
  const firstLine = text.slice(i, text.indexOf('\n') < 0 ? undefined : text.indexOf('\n'));
  const sep = (firstLine.match(/;/g)?.length ?? 0) > (firstLine.match(/,/g)?.length ?? 0) ? ';' : ',';
  for (; i < text.length; i++) {
    const c = text[i];
    if (quoted) {
      if (c === '"' && text[i + 1] === '"') {
        field += '"';
        i++;
      } else if (c === '"') quoted = false;
      else {
        if (c === '\n') line++;
        field += c;
      }
    } else if (c === '"' && field.trim() === '') {
      quoted = true;
      field = '';
    } else if (c === sep) {
      row.push(field);
      field = '';
    } else if (c === '\n' || c === '\r') {
      if (c === '\r' && text[i + 1] === '\n') i++;
      row.push(field);
      rows.push({ line: start, cells: row });
      row = [];
      field = '';
      start = ++line;
    } else field += c;
  }
  if (field !== '' || row.length) {
    row.push(field);
    rows.push({ line: start, cells: row });
  }
  return rows;
}

const KINDS: Record<string, DeviceKind> = {
  qlab: 'qlab',
  eos: 'eos',
  etc: 'eos',
  etceos: 'eos',
  ion: 'eos',
  ionxe: 'eos',
  gio: 'eos',
  element: 'eos',
  theatremix: 'theatremix',
  tmix: 'theatremix',
};

export const csvKind = (s: string): DeviceKind | undefined => KINDS[s.toLowerCase().replace(/[^a-z]/g, '')];

/** Read notes from CSV text. Rows that can't be used come back as problems. */
export function readCsvNotes(text: string): { notes: CsvNote[]; problems: CsvProblem[] } {
  const notes: CsvNote[] = [];
  const problems: CsvProblem[] = [];
  parseCsvLines(text).forEach(({ line, cells: cols }) => {
    if (cols.every((c) => !c.trim())) return;
    const kind = csvKind(cols[0] ?? '');
    if (!kind) {
      // The header row, or a comment: only worth mentioning past line 1.
      if (line > 1) problems.push({ line, text: `“${cols[0]}” isn’t QLab, EOS or TheatreMix` });
      return;
    }
    const cue = (cols[1] ?? '').trim();
    if (!cue) {
      problems.push({ line, text: 'no cue number' });
      return;
    }
    const at = parseCueTime(cols[2] ?? '');
    if (at === undefined) {
      problems.push({ line, text: `can’t read the time “${cols[2]}” (use m:ss, like 1:23)` });
      return;
    }
    const noteText = cols.slice(3).join(',').trim();
    notes.push({ line, kind, cue, at, text: noteText });
  });
  return { notes, problems };
}
