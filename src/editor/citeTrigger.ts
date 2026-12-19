// Zitieren und Verweisen beim Tippen: erkennt `\cite{…`, `[@…` und `\ref{…` vor der Schreibmarke (ohne DOM).

export type Trigger = {
  kind: "cite" | "ref";
  /** cite, citep, citet … bzw. ref, autoref, eqref, pageref */
  command: string;
  /** bereits gewählte Schlüssel (nur Zitate) */
  keys: string[];
  /** was gerade getippt wird */
  query: string;
  /** Zeichen vom Beginn des Auslösers bis zur Schreibmarke */
  length: number;
  /** Schreibweise mit `[@` statt `\cite{` */
  bracket: boolean;
};

const COMMAND = /\\(cite|citep|citet|autocite|parencite|textcite|ref|autoref|eqref|pageref)\{([^{}\\]{0,120})$/;
const BRACKET = /(^|[\s(])\[@([^[\]{}\\]{0,120})$/;

export function detectTrigger(before: string): Trigger | null {
  const command = COMMAND.exec(before);
  if (command) {
    const [whole, name, inner] = command;
    if (name.endsWith("ref")) return { kind: "ref", command: name, keys: [], query: inner, length: whole.length, bracket: false };
    const parts = inner.split(",");
    const query = parts.pop() ?? "";
    return { kind: "cite", command: name, keys: parts.map((part) => part.trim()).filter(Boolean), query: query.trimStart(), length: whole.length, bracket: false };
  }
  const bracket = BRACKET.exec(before);
  if (!bracket) return null;
  const parts = bracket[2].split(";");
  const query = (parts.pop() ?? "").replace(/^\s*@?/, "");
  const keys = parts.map((part) => part.trim().replace(/^@/, "")).filter(Boolean);
  return { kind: "cite", command: "cite", keys, query, length: bracket[0].length - bracket[1].length, bracket: true };
}

/** Text, der den Auslöser ersetzt, wenn ein weiterer Schlüssel folgen soll. */
export function continueWith(trigger: Trigger, key: string): string {
  const keys = [...trigger.keys, key];
  return trigger.bracket ? `[@${keys.join("; @")}; @` : `\\${trigger.command}{${keys.join(",")},`;
}
