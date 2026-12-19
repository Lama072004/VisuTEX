/**
 * TeX-Meldungen in Alltagssprache. Rust (`core/texlog.rs`) erkennt die Art (`kind`) und die Parameter
 * (`args`); hier stehen die Texte. Die deutschen Texte sind die i18n-Schlüssel (`npm run i18n`),
 * `{0}`, `{1}` … sind Platzhalter, die erst NACH der Übersetzung gefüllt werden.
 * Ohne DOM, damit in Node testbar.
 */
import type { TexMessage } from "../api";

/** Was die Karte anbietet: zur Stelle springen (Standard), fehlende Pakete nachladen, neu kompilieren. */
export type TexErrorAction = "jump" | "packages" | "recompile";

type Entry = { title: string; explanation: string; tip?: string; action?: TexErrorAction };

export const TEX_ERRORS: Record<string, Entry> = {
  "undefined-command": {
    title: "Unbekannter Befehl {0}",
    explanation: "TeX kennt diesen Befehl nicht. Häufig ist es ein Tippfehler oder das Paket, das ihn bereitstellt, ist nicht eingebunden.",
    tip: "Schreibweise prüfen oder das passende Paket unter Layout › Präambel ergänzen.",
  },
  "undefined-environment": {
    title: "Unbekannte Umgebung „{0}“",
    explanation: "Eine Umgebung mit diesem Namen gibt es nicht. Häufig fehlt das Paket, das sie bereitstellt, oder der Name ist falsch geschrieben.",
    tip: "Namen prüfen oder das passende Paket in der Präambel ergänzen.",
  },
  "begin-end-mismatch": {
    title: "Umgebung „{0}“ wurde falsch beendet",
    explanation: "Die in Zeile {1} begonnene Umgebung „{0}“ wird durch das Ende von „{2}“ geschlossen. Eine Umgebung wurde nicht oder in falscher Reihenfolge beendet.",
    tip: "Prüfen, ob zu jedem Anfang genau ein passendes Ende gehört.",
  },
  "missing-begin-document": {
    title: "Dokumentbeginn fehlt",
    explanation: "TeX hat Text oder Befehle gefunden, bevor das eigentliche Dokument beginnt. Häufig fehlt der Beginn des Dokuments oder in der Präambel steht ein Fehler.",
    tip: "Die Präambel auf Tippfehler und überzählige Zeichen prüfen.",
  },
  "preamble-only": {
    title: "{0} gehört in die Präambel",
    explanation: "Dieser Befehl darf nur im Kopf des Dokuments stehen, nicht im Text.",
    tip: "Den Befehl in die Präambel verschieben.",
  },
  "missing-dollar": {
    title: "Mathematik-Zeichen fehlt",
    explanation: "TeX hat ein Zeichen gefunden, das nur in Formeln erlaubt ist (zum Beispiel ^ oder _), oder eine Formel wurde nicht geschlossen. Häufig fehlt ein Dollarzeichen.",
    tip: "Formeln über Einfügen › Formel anlegen oder das Zeichen mit einem Gegenschrägstrich davor schreiben.",
  },
  "missing-brace": {
    title: "Klammer {0} fehlt",
    explanation: "Eine geschweifte Klammer wurde geöffnet, aber nicht geschlossen (oder umgekehrt).",
    tip: "Klammern in der markierten Zeile und davor zählen.",
  },
  "extra-brace": {
    title: "Überzählige schließende Klammer",
    explanation: "Es gibt mehr schließende als öffnende geschweifte Klammern, oder eine Formel wurde nicht richtig geöffnet.",
    tip: "Klammern in der markierten Zeile und davor prüfen.",
  },
  "runaway-argument": {
    title: "Argument von {0} nicht abgeschlossen",
    explanation: "Ein Befehl wartet auf eine schließende Klammer, die nicht kommt. Der Absatz oder die Datei endete vorher.",
    tip: "Die Klammern des genannten Befehls prüfen.",
  },
  "missing-item": {
    title: "Listenpunkt fehlt",
    explanation: "In einer Liste steht Text vor dem ersten Listenpunkt, oder ein Listenpunkt fehlt.",
    tip: "Jeden Eintrag einer Liste als eigenen Listenpunkt anlegen.",
  },
  "no-line-to-end": {
    title: "Zeilenumbruch an falscher Stelle",
    explanation: "Hier gibt es keine Zeile, die man umbrechen könnte. Häufig steht ein erzwungener Zeilenumbruch direkt nach einem Absatzende oder in einer Leerzeile.",
    tip: "Den überzähligen Zeilenumbruch entfernen oder stattdessen einen neuen Absatz beginnen.",
  },
  "misplaced-ampersand": {
    title: "Zeichen & an falscher Stelle",
    explanation: "Das Zeichen & trennt nur Spalten in Tabellen und Formelblöcken. Im normalen Text muss es mit einem Gegenschrägstrich davor geschrieben werden.",
    tip: "Im Text „&“ mit Gegenschrägstrich schreiben oder eine Tabelle verwenden.",
  },
  "extra-column": {
    title: "Zu viele Spalten in der Tabellenzeile",
    explanation: "Diese Zeile hat mehr Zellen, als die Tabelle Spalten hat. Überzählige Zellen werden nicht dargestellt.",
    tip: "Spaltenanzahl der Tabelle oder die Zeile anpassen.",
  },
  "illegal-unit": {
    title: "Ungültige Maßeinheit",
    explanation: "Bei einer Größenangabe fehlt die Einheit oder sie ist falsch geschrieben (erlaubt sind zum Beispiel pt, mm, cm, em).",
    tip: "Die Größenangabe mit gültiger Einheit schreiben.",
  },
  "missing-number": {
    title: "Zahl fehlt",
    explanation: "An dieser Stelle erwartet TeX eine Zahl oder Größe. Häufig fehlt ein Wert oder ein Befehl wurde falsch verwendet.",
    tip: "Den Befehl in der markierten Zeile prüfen.",
  },
  "double-script": {
    title: "Doppelter Exponent oder Index ({0})",
    explanation: "Ein Zeichen in einer Formel hat zwei Hochstellungen oder zwei Tiefstellungen. Dahinter muss eine Klammer stehen.",
    tip: "Die Formel mit geschweiften Klammern gruppieren.",
  },
  "unicode-char": {
    title: "Zeichen {0} wird nicht dargestellt",
    explanation: "Die Schrift enthält dieses Zeichen nicht oder TeX kann es nicht verarbeiten.",
    tip: "Ein anderes Zeichen verwenden oder eine Schrift wählen, die das Zeichen enthält.",
  },
  "file-not-found": {
    title: "Datei „{0}“ nicht gefunden",
    explanation: "TeX findet diese Datei weder im Projektordner noch im mitgelieferten TeX-Bundle. Meist ist es ein Paket, das nachgeladen werden kann.",
    tip: "Paket nachladen oder die Datei in den Projektordner legen.",
    action: "packages",
  },
  "option-clash": {
    title: "Widersprüchliche Optionen für das Paket {0}",
    explanation: "Das Paket wurde zweimal mit unterschiedlichen Optionen eingebunden, zum Beispiel einmal von der Dokumentklasse und einmal von Ihnen.",
    tip: "Das Paket nur einmal laden und alle Optionen dort angeben.",
  },
  "job-aborted": {
    title: "Kompilierung abgebrochen",
    explanation: "TeX musste aufhören, weil es nicht weiterkam. Meist steht davor eine weitere Fehlermeldung, die die Ursache nennt.",
    tip: "Zuerst die erste Fehlermeldung beheben.",
  },
  "too-many-floats": {
    title: "Zu viele Abbildungen oder Tabellen auf einmal",
    explanation: "Es warten zu viele schwimmende Elemente auf einen Platz. Häufig hilft es, dazwischen Text zu setzen oder die Positionierung zu lockern.",
    tip: "Positionierung der Abbildungen lockern oder Abbildungen weiter verteilen.",
  },
  "undefined-reference": {
    title: "Verweis „{0}“ ist nicht definiert",
    explanation: "Zu diesem Verweis gibt es kein Beschriftungsziel. Das Ziel fehlt oder der Name ist falsch geschrieben. Nach dem Ändern genügt meist ein erneutes Kompilieren.",
    tip: "Namen des Ziels prüfen und neu kompilieren.",
    action: "recompile",
  },
  "undefined-citation": {
    title: "Literaturverweis „{0}“ nicht gefunden",
    explanation: "Zu diesem Zitat gibt es keinen Eintrag im Literaturverzeichnis. Der Schlüssel ist falsch geschrieben oder der Eintrag fehlt.",
    tip: "Schlüssel und Literaturverwaltung prüfen und neu kompilieren.",
    action: "recompile",
  },
  "multiply-defined-label": {
    title: "Beschriftungsname „{0}“ doppelt vergeben",
    explanation: "Zwei Stellen verwenden denselben Namen, Verweise zeigen deshalb womöglich auf die falsche.",
    tip: "Einen der beiden Namen ändern.",
  },
  rerun: {
    title: "Erneutes Kompilieren nötig",
    explanation: "Verweise und Verzeichnisse haben sich geändert. Nach einem weiteren Lauf stimmen sie wieder.",
    action: "recompile",
  },
  "font-shape": {
    title: "Schriftschnitt nicht vorhanden",
    explanation: "Die gewählte Schrift gibt es in dieser Form (zum Beispiel fett oder kursiv) nicht. TeX nimmt einen ähnlichen Schnitt.",
    tip: "Eine andere Schrift oder einen anderen Schnitt wählen.",
  },
  bibtex: {
    title: "Hinweis zum Literaturverzeichnis",
    explanation: "Beim Aufbau des Literaturverzeichnisses ist etwas aufgefallen: {0}",
    tip: "Literaturdatei und Zitierschlüssel prüfen.",
  },
  "prepare-note": {
    title: "Hinweis zur Vorbereitung",
    explanation: "{0}",
  },
};

/** Platzhalter `{0}`, `{1}` … durch Parameter ersetzen; unbekannte Platzhalter bleiben stehen. */
export function fill(text: string, args: readonly string[] | undefined): string {
  return text.replace(/\{(\d+)\}/g, (whole, index: string) => {
    const value = args?.[Number(index)];
    return value === undefined ? whole : value;
  });
}

export type TexExplanation = {
  title: string;
  explanation: string;
  tip: string | null;
  action: TexErrorAction | null;
  /** false: unbekannte Art – `explanation` ist die Originalmeldung */
  known: boolean;
};

/** Alltagstext einer Meldung; `t` übersetzt die Tabellentexte. */
export function explain(message: Pick<TexMessage, "kind" | "args" | "message">, t: (text: string) => string): TexExplanation {
  const entry = message.kind ? TEX_ERRORS[message.kind] : undefined;
  if (!entry) {
    return { title: t("TeX meldet ein Problem"), explanation: message.message, tip: null, action: null, known: false };
  }
  return {
    title: fill(t(entry.title), message.args),
    explanation: fill(t(entry.explanation), message.args),
    tip: entry.tip ? fill(t(entry.tip), message.args) : null,
    action: entry.action ?? null,
    known: true,
  };
}

/** Schlüssel zum Zusammenfassen gleicher Meldungen (nur Anzeige). */
export function groupKey(message: Pick<TexMessage, "kind" | "args" | "severity" | "message" | "file">): string {
  if (!message.kind) return `?${message.severity}|${message.message}`;
  return `${message.severity}|${message.kind}|${(message.args ?? []).join("\u0001")}`;
}

/** Gleiche Art und Parameter zusammenfassen; Reihenfolge der ersten Vorkommen bleibt. */
export function groupMessages<T extends Pick<TexMessage, "kind" | "args" | "severity" | "message" | "file">>(messages: readonly T[]): { message: T; count: number }[] {
  const groups = new Map<string, { message: T; count: number }>();
  for (const message of messages) {
    const key = groupKey(message);
    const existing = groups.get(key);
    if (existing) existing.count += 1;
    else groups.set(key, { message, count: 1 });
  }
  return [...groups.values()];
}

/** Ist ein Sprung ins Hauptdokument möglich? (Meldung stammt nicht aus einer fremden Datei.) */
export function canJump(message: Pick<TexMessage, "line" | "file">): boolean {
  return message.line !== null && message.line !== undefined && !message.file;
}
