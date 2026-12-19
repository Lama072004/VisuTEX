/**
 * Formularlogik für Argumente unbekannter Befehle und Umgebungen (R4): rein, ohne Oberfläche.
 * Rust zerlegt den Code (`parseInvocation`) und setzt ihn wieder zusammen (`replaceArgs`);
 * hier werden aus der Zerlegung Felder und aus den Feldwerten die Änderungsliste.
 * ACHTUNG: `outer`/`inner`/`trailing` der Zerlegung sind UTF-8-Byte-Offsets – nie zum Schneiden
 * von JavaScript-Strings verwenden; es zählen nur `index`, `present`, `value`, `plain`.
 */
import type { ArgChange, ArgFieldType, CommandArgSpec, CommandSignature, ParsedInvocation } from "../api";

/** toggle: Stern/Zeichen · text: Klartext (wird geschützt) · raw: Wert unverändert · latex: LaTeX-Code · choice: Auswahl · fixed: nicht änderbar */
export type FieldMode = "toggle" | "text" | "raw" | "latex" | "choice" | "fixed";

export type FormField = {
  index: number;
  spec: CommandArgSpec;
  label: string;
  mode: FieldMode;
  fieldType: ArgFieldType;
  optional: boolean;
  /** aktueller Zustand: vorhanden/verwendet */
  present: boolean;
  /** aktueller Anzeigewert (bei `text` Klartext, sonst Rohwert) */
  value: string;
  initialPresent: boolean;
  /** Rohwert (LaTeX) der Spanne im Original, "" wenn nicht vorhanden */
  initialLatex: string;
  /** Anzeigewert beim Öffnen (bei `text` Klartext) */
  initialValue: string;
};

/** Sind `{}` (ohne mit `\` maskierte) ausgeglichen? */
export function isBalanced(latex: string): boolean {
  let depth = 0;
  for (let index = 0; index < latex.length; index += 1) {
    const char = latex[index];
    if (char === "\\") {
      index += 1;
    } else if (char === "{") {
      depth += 1;
    } else if (char === "}") {
      depth -= 1;
      if (depth < 0) return false;
    }
  }
  return depth === 0;
}

/** Beschriftung übersetzen; „Argument n“ (von Rust erzeugt) bekommt Nummer + übersetztes Wort. */
export function localizedLabel(label: string, t: (text: string) => string): string {
  const numbered = /^Argument (\d+)$/.exec(label);
  return numbered ? `${t("Argument")} ${numbered[1]}` : t(label);
}

/** Felder aus einer Zerlegung (nur Argumente der Signatur; überzählige Gruppen siehe `extraGroups`). */
export function buildFields(parsed: ParsedInvocation, t: (text: string) => string = (text) => text): FormField[] {
  const fields: FormField[] = [];
  for (const span of parsed.invocation.spans) {
    if (span.index === null) continue;
    const spec = parsed.signature.args[span.index];
    if (!spec) continue;
    const optional = spec.optional || spec.kind === "optional" || spec.kind === "star" || spec.kind === "token";
    const fieldType: ArgFieldType = spec.field ?? "text";
    let mode: FieldMode;
    let value = span.value;
    if (spec.kind === "star" || spec.kind === "token") {
      mode = "toggle";
      value = "";
    } else if (spec.kind === "verbatim" || spec.kind === "body") {
      mode = "fixed";
    } else if (fieldType === "choice" && (spec.choices?.length ?? 0) > 0) {
      mode = "choice";
    } else if (fieldType === "latex") {
      mode = "latex";
    } else if (fieldType === "text") {
      // Klartext liefert Rust (`plainText`); die Maskierung beim Speichern macht ebenfalls Rust
      const plain = span.plain ? (span.plainText ?? null) : null;
      mode = plain === null ? "latex" : "text";
      if (plain !== null) value = plain;
    } else {
      mode = "raw";
    }
    if (!span.present && optional && spec.default && mode !== "toggle") value = spec.default;
    fields.push({
      index: span.index,
      spec,
      label: localizedLabel(spec.label || "", t),
      mode,
      fieldType,
      optional,
      present: span.present,
      value,
      initialPresent: span.present,
      initialLatex: span.present ? span.value : "",
      initialValue: value,
    });
  }
  return fields;
}

/** Überzählige Gruppen hinter den Argumenten (schreibgeschützt, z. B. der folgende Text `{b}`). */
export function extraGroups(parsed: ParsedInvocation): string[] {
  return parsed.invocation.spans.filter((span) => span.index === null).map((span) => span.value);
}

/** Wert eines Feldes, wie er an Rust geht (bei `text` Klartext – Rust maskiert). */
export function fieldLatex(field: FormField): string {
  // Dateipfade: Windows-Backslashes zu `/` (LaTeX versteht nur diese zuverlässig)
  if (field.fieldType === "file" && field.mode === "raw") return field.value.replace(/\\/g, "/");
  return field.value;
}

/** Fehler eines Feldes (null = in Ordnung) – nur das, was sich ohne Rust prüfen lässt. */
export function fieldError(field: FormField, t: (text: string) => string): string | null {
  if (field.mode === "toggle" || field.mode === "fixed" || field.mode === "choice" || field.mode === "text") return null;
  if (field.optional && !field.present) return null;
  const latex = fieldLatex(field);
  if (!isBalanced(latex)) return t("Geschweifte Klammern sind nicht ausgeglichen.");
  if (/\\$/.test(latex) && !/\\\\$/.test(latex)) return t("Der Wert darf nicht mit einem einzelnen Backslash enden.");
  return null;
}

/** Änderungsliste für `replaceArgs`: nur Felder, die sich gegenüber dem Original geändert haben. */
export function changesFromFields(fields: FormField[]): ArgChange[] {
  const changes: ArgChange[] = [];
  for (const field of fields) {
    if (field.mode === "fixed") continue;
    if (field.mode === "toggle") {
      if (field.present !== field.initialPresent) changes.push({ index: field.index, value: field.present ? "" : null });
      continue;
    }
    const nowPresent = field.optional ? field.present : true;
    if (!field.initialPresent && !nowPresent) continue;
    if (field.initialPresent && !nowPresent) {
      changes.push({ index: field.index, value: null });
      continue;
    }
    const value = fieldLatex(field);
    const plain = field.mode === "text";
    if (!field.initialPresent && value === "") continue;
    if (field.initialPresent && value === (plain ? field.initialValue : field.initialLatex)) continue;
    changes.push(plain ? { index: field.index, value, plain: true } : { index: field.index, value });
  }
  return changes;
}

/** Leerer Aufruf zum Einfügen: Pflichtargumente als leere Gruppen, optionale weggelassen. */
export function skeletonFor(signature: CommandSignature): string {
  let tail = "";
  for (const arg of signature.args) {
    if (arg.optional) continue;
    if (arg.kind === "mandatory") tail += "{}";
    else if (arg.kind === "delimited" && arg.open && arg.close) tail += `${arg.open}${arg.close}`;
  }
  return signature.kind === "environment" ? `\\begin{${signature.name}}${tail}` : `\\${signature.name}${tail}`;
}

/** Argumentteil einer Umgebungskopfzeile (`\begin{name}…` ohne den Namen). */
export function environmentArgs(head: string, name: string): string {
  const prefix = `\\begin{${name}}`;
  return head.startsWith(prefix) ? head.slice(prefix.length) : head;
}

/** Vorschau-Code: Befehl unverändert, Umgebung mit Platzhalterinhalt und `\end`. */
export function previewCode(code: string, signature: CommandSignature, placeholder: string): string {
  return signature.kind === "environment" ? `${code}\n${placeholder}\n\\end{${signature.name}}` : code;
}

/** Kurzfassung für lesbare Chips: „Beschriftung: Wert1 · Wert2“ (leere Werte entfallen). */
export function summaryOf(parsed: ParsedInvocation, t: (text: string) => string = (text) => text): string {
  const values = parsed.invocation.spans
    .filter((span) => span.present && span.index !== null)
    .map((span) => (span.plain ? span.plainText ?? span.value : span.value).trim())
    .filter((value) => value !== "");
  const title = parsed.signature.label ? t(parsed.signature.label) : `\\${parsed.signature.name}`;
  return values.length > 0 ? `${title}: ${values.join(" · ")}` : title;
}

/** Umdefinierte Standard-Interna, die keine einfügbaren Befehle sind. */
const REDEFINED_INTERNALS = new Set([
  "maketitle", "chapter", "section", "subsection", "subsubsection", "paragraph", "subparagraph", "part", "thepage", "today",
  "thesection", "thesubsection", "thechapter", "thefigure", "thetable", "theequation", "headrulewidth", "footrulewidth",
  "labelitemi", "labelitemii", "labelitemiii", "labelitemiv", "labelenumi", "labelenumii", "labelenumiii", "labelenumiv",
  "baselinestretch", "arraystretch", "abstractname", "contentsname", "refname", "bibname", "figurename", "tablename",
]);

/** Signaturen für das Menüband: eigene Definitionen aus Präambel/Add-on, zerlegbar, nach Name sortiert. */
export function ribbonSignatures(signatures: CommandSignature[]): CommandSignature[] {
  return signatures
    .filter(
      (signature) =>
        (signature.source === "preamble" || signature.source === "addon") &&
        signature.supported &&
        !signature.name.includes("@") &&
        !REDEFINED_INTERNALS.has(signature.name),
    )
    .sort((a, b) => a.name.localeCompare(b.name));
}
