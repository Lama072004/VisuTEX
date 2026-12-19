/**
 * LaTeX-Kommentare (`% …`) als Randkommentare wie in Word: aus reinen Kommentarblöcken
 * wird der lesbare Text gewonnen (ohne `%` und ohne Trennlinien wie `% =====`), und
 * bearbeiteter Text wird wieder zu Kommentarzeilen. Trennlinien am Anfang/Ende bleiben
 * beim Bearbeiten erhalten, unveränderter Text lässt den Originalcode unangetastet.
 */

type CommentLine = { raw: string; text: string; separator: boolean };

function parseLine(line: string): CommentLine {
  const trimmed = line.trim();
  const text = trimmed.replace(/^%+ ?/, "").replace(/\s+$/, "");
  // Trennlinien: nur Zeichen wie = - * # ~ _ . + (mindestens drei)
  const separator = /^[=\-*#~_.+\s]{3,}$/.test(text);
  return { raw: line, text, separator };
}

function lines(raw: string): CommentLine[] {
  return raw.split("\n").filter((line) => line.trim() !== "").map(parseLine);
}

/** Nur Trennlinien (z. B. `% ====`) – im Editor nicht als Kommentar anzeigen. */
export function isDividerOnly(raw: string): boolean {
  const parsed = lines(raw);
  return parsed.length > 0 && parsed.every((line) => line.separator);
}

/** Lesbarer Kommentartext ohne `%`, ohne Trennlinien. */
export function commentText(raw: string): string {
  const parsed = lines(raw).filter((line) => !line.separator);
  return parsed.map((line) => line.text).join("\n").trim();
}

/** Ersetzt den Text eines Kommentarblocks; Trennlinien am Anfang und Ende bleiben stehen. */
export function replaceCommentText(raw: string, text: string): string {
  const parsed = lines(raw);
  let start = 0;
  while (start < parsed.length && parsed[start].separator) start += 1;
  let end = parsed.length;
  while (end > start && parsed[end - 1].separator) end -= 1;
  const indent = (parsed[start] ?? parsed[0])?.raw.match(/^\s*/)?.[0] ?? "";
  const body = text
    .split("\n")
    .map((line) => line.replace(/\s+$/, ""))
    .map((line) => (line ? `${indent}% ${line}` : `${indent}%`));
  return [...parsed.slice(0, start).map((line) => line.raw), ...body, ...parsed.slice(end).map((line) => line.raw)].join("\n");
}

/** Neuer Kommentarblock aus Klartext. */
export function newComment(text: string): string {
  return replaceCommentText("", text);
}

/** Nur Kommentare (mindestens eine `%`-Zeile, sonst Leerraum) – keine Vorschau nötig. */
export function isCommentOnly(latex: string): boolean {
  const lines = latex.split("\n").map((line) => line.trim()).filter(Boolean);
  return lines.length > 0 && lines.every((line) => line.startsWith("%"));
}

/** Notiz aus einem PDF (R2.3, Rust `core::pdf_notes::PdfNote`) – nur die hier gebrauchten Felder. */
export type NoteForComment = {
  page: number;
  author: string;
  contents: string;
  modified: string;
  kind: string;
  replies: Array<{ author: string; contents: string; modified: string }>;
};

/** Beschriftungen (übersetzt von der Oberfläche) */
export type NoteLabels = { note: string; page: string; reply: string; markOnly: string };

function noteDate(iso: string, locale: string): string {
  if (!/^\d{4}-\d{2}-\d{2}/.test(iso)) return "";
  const date = new Date(`${iso.slice(0, 10)}T12:00:00`);
  return Number.isNaN(date.getTime()) ? "" : date.toLocaleDateString(locale);
}

/** Einzeiliger, ungefährlicher Kommentartext: Steuerzeichen und Zeilenumbrüche entfernt. */
function oneLine(text: string): string {
  return Array.from(text)
    .map((character) => (character < " " || character === " " || character === " " ? " " : character))
    .join("")
    .replace(/\s+/g, " ")
    .trim();
}

/**
 * Güte der Zuordnung einer PDF-Notiz: Rust meldet „genau“, wenn die Seite des kommentierten PDFs zur
 * Kompilierung passt. Gehört die Kompilierung (SyncTeX + Blockzeilen) nicht zum aktuellen Dokumentstand
 * oder liegt die Notiz auf einer gedrehten Seite, ist sie höchstens „ungefähr“.
 */
export function noteQuality(
  rust: "exact" | "approximate" | "none",
  approximateNote: boolean,
  compiledIsCurrent: boolean,
): "exact" | "approximate" | "none" {
  if (rust === "none") return "none";
  if (rust === "exact" && (approximateNote || !compiledIsCurrent)) return "approximate";
  return rust;
}

type PickableNote = { quality: "exact" | "approximate" | "none"; block: number | null };

/**
 * Übernommene PDF-Notizen (Review N9): gewählt über den **Index** (gleiche Notiz-ID kann mehrfach
 * vorkommen), nur sichtbare (bei „nur genau“) und ohne Ziel nur, wenn am Dokumentende gesammelt wird.
 */
export function pickPdfNotes<T extends PickableNote>(
  entries: T[],
  chosen: ReadonlySet<number>,
  onlyExact: boolean,
  collectUnplaced: boolean,
): T[] {
  return entries.filter(
    (entry, index) =>
      chosen.has(index) && (!onlyExact || entry.quality === "exact") && (collectUnplaced || entry.block !== null),
  );
}

/**
 * Kommentarblock für eine PDF-Notiz, z. B. `% Notiz (B. Treuer, 12.11.2026, S. 3): Bitte Quelle ergänzen.`
 * Jede Zeile beginnt mit `%` – der Text kann keinen LaTeX-Code ausführen.
 */
export function noteComment(note: NoteForComment, labels: NoteLabels, locale = "de-DE"): string {
  const head = [oneLine(note.author), noteDate(note.modified, locale), `${labels.page} ${note.page + 1}`].filter(Boolean).join(", ");
  const contents = note.contents.replace(/\r\n?/g, "\n").split("\n").map(oneLine);
  const body = contents.some(Boolean) ? contents : [labels.markOnly];
  const lines = [`${labels.note} (${head}): ${body[0]}`, ...body.slice(1).map((line) => `  ${line}`)];
  for (const reply of note.replies) {
    const who = [oneLine(reply.author), noteDate(reply.modified, locale)].filter(Boolean).join(", ");
    const replyLines = reply.contents.replace(/\r\n?/g, "\n").split("\n").map(oneLine);
    lines.push(`  ${labels.reply}${who ? ` (${who})` : ""}: ${replyLines[0] ?? ""}`, ...replyLines.slice(1).map((line) => `    ${line}`));
  }
  return newComment(lines.join("\n"));
}
