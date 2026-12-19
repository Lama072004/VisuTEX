// Gemeinsame Typen und reine Helfer des Arbeitsbereichs (Dokumentzustand, Wiederherstellung, Maße, Vorlagen).
import type { EmbeddedAsset, OpenedProject, Project } from "../api";
import type { AppPrefs } from "../components/Backstage";
import type { BlockLines } from "../editor/syncLines";
import type { DocumentSettings } from "../latex/settings";
import { RECOVERY_KEY } from "./windowContext";

/** CSS-Pixel je Millimeter. */
export const MM = 96 / 25.4;
/** Abstand zwischen den Seiten der Seitenansicht (px). */
export const PAGE_GAP = 28;
export const labelPattern = /^[A-Za-z0-9:._-]+$/;

export type Recovery = { name: string; savedAt: number; root: string; path: string | null; kind: "visutex" | "tex"; temporary: boolean; project: Project; partial?: boolean };
/** Angebotene Wiederherstellung mit ihrem Schlüssel (eigene Sitzung oder verwaiste eines anderen Fensters). */
export type OfferedRecovery = Recovery & { key: string };

export function loadRecovery(key: string = RECOVERY_KEY): OfferedRecovery | null {
  try {
    const value = JSON.parse(localStorage.getItem(key) ?? "null") as Recovery | null;
    return value?.project ? { ...value, key } : null;
  } catch {
    return null;
  }
}

export { documentJson, stripPreviews } from "./documentJson";

export function fileName(path: string | null) {
  return path ? path.split(/[\\/]/).pop() ?? path : "";
}

/** `partial`: Teildatei ohne Präambel (`.tex`) – gespeichert wird nur der Inhalt (`core::partial_file`). */
export type DocState = { root: string; path: string | null; kind: "visutex" | "tex"; temporary: boolean; stamp: OpenedProject["stamp"]; name: string; includedFiles?: string[]; partial?: boolean };

/** Stand beim Wechsel in die Code-Ansicht (Vergleichsbasis für Code → Dokument). */
export type CodeBase = { code: string; generatedPreamble: string; assets: EmbeddedAsset[]; blockLines?: BlockLines };

/** Spiegel des Arbeitsbereichs für Callbacks (`stateRef`, bei jedem Render überschrieben). */
export type StateSnapshot = { settings: DocumentSettings; customPreamble: string | null; mode: "visual" | "code"; code: string; docState: DocState | null; dirty: boolean; prefs: AppPrefs };

export type Notice = { id: number; message: string; kind: "info" | "error" };

export const TIKZ_TEMPLATES = {
  tikzpicture: "\\draw[->] (0,0) -- (4,0) node[right] {$x$};\n\\draw[->] (0,0) -- (0,3) node[above] {$y$};\n\\draw[thick, blue, domain=0:3.5, smooth] plot (\\x, {0.2*\\x*\\x});",
  circuitikz: "\\draw (0,0) to[V, v=$U$] (0,3) to[R, l=$R_1$] (3,3) to[C, l=$C$] (3,0) -- (0,0);",
};

export const LATEX_TABLE_TEMPLATE =
  "\\begin{table}[htbp]\n  \\centering\n  \\begin{tabular}{lrr}\n    \\hline\n    Größe & Wert & Einheit \\\\\n    \\hline\n    Spannung & 230 & V \\\\\n    Strom & 10 & A \\\\\n    \\hline\n  \\end{tabular}\n  \\caption{Beschriftung}\n  \\label{tab:beispiel}\n\\end{table}";
