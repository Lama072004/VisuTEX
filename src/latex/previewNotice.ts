// K1: Gründe, warum die Seitenansicht nur eine Vorschau ist (Zähler kommen aus core/analysis.rs).
import type { PreviewLimit } from "../api";

type Entry = { one: string; many: string };

/** Texte je Art; die Zahl wird vorangestellt („7 Fußnoten – …“). */
export const PREVIEW_LIMIT_TEXTS: Record<string, Entry> = {
  footnotes: {
    one: "Fußnote – ihr Platz wird in der Vorschau nicht abgezogen",
    many: "Fußnoten – ihr Platz wird in der Vorschau nicht abgezogen",
  },
  floats: {
    one: "Gleitobjekt – TeX kann es verschieben",
    many: "Gleitobjekte – TeX kann sie verschieben",
  },
  "raw-blocks": {
    one: "Rohblock ohne visuelle Entsprechung – seine Höhe ist geschätzt",
    many: "Rohblöcke ohne visuelle Entsprechung – ihre Höhe ist geschätzt",
  },
  includes: {
    one: "eingebundene Datei – ihr Satz erscheint erst im PDF",
    many: "eingebundene Dateien – ihr Satz erscheint erst im PDF",
  },
  "long-tables": {
    one: "Tabelle über Seitengrenzen – Umbrüche darin sind nur grob",
    many: "Tabellen über Seitengrenzen – Umbrüche darin sind nur grob",
  },
};

const ORDER = Object.keys(PREVIEW_LIMIT_TEXTS);

/** Zeilen für das Kurzfenster: feste Reihenfolge, Singular/Plural, unbekannte Arten und Nullen entfallen. */
export function limitLines(limits: readonly PreviewLimit[] | undefined, t: (text: string) => string): string[] {
  const known = (limits ?? []).filter((limit) => limit.count > 0 && ORDER.includes(limit.kind));
  known.sort((a, b) => ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind));
  return known.map((limit) => {
    const entry = PREVIEW_LIMIT_TEXTS[limit.kind];
    return `${limit.count} ${t(limit.count === 1 ? entry.one : entry.many)}`;
  });
}
