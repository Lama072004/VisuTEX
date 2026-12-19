// Teildateien ohne Präambel (Kapitel, allein geöffnet; Review-Nachprüfung M-2). Ohne Abhängigkeiten, damit
// die Node-Tests sie direkt laden können. Gegenstück in Rust: `core/partial_file.rs`.

/**
 * Teildatei ohne Präambel, solange keine eigene Präambel gesetzt ist: Vorschau und Code-Ansicht zeigen das
 * vollständige Dokument mit erzeugter Präambel, `docCode` hält dagegen den Dateiinhalt (ohne Präambel);
 * gespeichert wird nur der Inhalt.
 */
export function isPartialDocument(state: { docState: { partial?: boolean } | null; customPreamble: string | null }): boolean {
  return state.docState?.partial === true && state.customPreamble === null;
}

/** Text ohne `\begin{document}` (Inhalt einer Teildatei)? */
export function lacksDocument(code: string): boolean {
  // Kommentare zählen nicht (`% früher: \begin{document}`), `\%` ist kein Kommentar
  return !/\\begin\s*\{document\}/.test(code.replace(/(^|[^\\])%.*$/gm, "$1"));
}

/**
 * Inhalt einer Teildatei aus dem Code der Code-Ansicht: der Text selbst oder der Körper, wenn er mit genau der
 * erzeugten Präambel eingerahmt ist. `null`: eigene Präambel oder Text nach dem Dokumentende.
 */
export function partialBody(code: string, generatedPreamble: string): string | null {
  if (lacksDocument(code)) return code;
  const opening = `${generatedPreamble.trim()}\n\\begin{document}`;
  const closing = "\\end{document}";
  const text = code.replace(/\r\n/g, "\n").trim();
  if (!generatedPreamble.trim() || !text.startsWith(opening) || !text.endsWith(closing)) return null;
  return `${text.slice(opening.length, -closing.length).replace(/^\n+/, "").trimEnd()}\n`;
}

/** Inhalt einer Teildatei zum Setzen in ein vollständiges Dokument einrahmen (wie der Export). */
export function wrapPartial(body: string, generatedPreamble: string): string {
  return `${generatedPreamble}\\begin{document}\n\n${body.trimEnd()}\n\n\\end{document}\n`;
}
