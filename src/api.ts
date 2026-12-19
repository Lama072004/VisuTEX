/**
 * Typisierte Aufrufe der Rust-Commands (`src-tauri/src/lib.rs`).
 * Die gesamte LaTeX-, Datei-, Kompilier-, Zotero- und Add-on-Logik liegt in Rust;
 * das Frontend ruft nur diese Funktionen auf.
 */
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { emit, listen } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import type { JSONContent } from "@tiptap/core";
import type { MacroDef } from "./latex/miniRender";
import type { Sketch } from "./sketch/SketchPad";
import type { DocumentSettings } from "./latex/settings";
import type { SlideDeck } from "./slides/model";
import type { AddonPayload, AddonRequest } from "./addons/hostBridge";
import { isProjectRelativePath } from "./projectPaths";

// --- Signaturen unbekannter Befehle (R4). ACHTUNG: `outer`, `inner` und `trailing` sind UTF-8-Byte-Offsets im Rust-String,
// keine JavaScript-Zeichenindizes (bei Umlauten verschieden); im Frontend nur `value` und `index` verwenden.
export type ArgKind = "mandatory" | "optional" | "star" | "token" | "delimited" | "verbatim" | "body";
export type ArgFieldType = "text" | "latex" | "number" | "length" | "color" | "label" | "cite" | "file" | "choice";
export type CommandArgSpec = {
  kind: ArgKind;
  optional: boolean;
  label: string;
  field: ArgFieldType;
  default?: string;
  open?: string;
  close?: string;
  choices?: string[];
};
export type CommandSignature = {
  name: string;
  kind: "command" | "environment";
  args: CommandArgSpec[];
  source: "preamble" | "catalog" | "addon" | "usage";
  label?: string;
  group?: string;
  body?: string;
  supported: boolean;
};
export type ArgSpan = {
  index: number | null;
  kind: ArgKind;
  present: boolean;
  outer: [number, number];
  inner: [number, number];
  value: string;
  plain: boolean;
  /** Inhalt als Klartext (nur wenn `plain`); Maskierung macht Rust */
  plainText?: string | null;
};
export type CommandInvocation = { name: string; kind: "command" | "environment"; spans: ArgSpan[]; trailing: [number, number] };
export type ParsedInvocation = { signature: CommandSignature; invocation: CommandInvocation };
/** `plain: true`: `value` ist Klartext, Rust maskiert ihn */
export type ArgChange = { index: number; value: string | null; plain?: boolean };

export type EmbeddedAsset = { path: string; mime: string; base64: string };
export type LiteratureReport = {
  entries: Array<{ key: string; entryType: string; author: string; year: string; title: string; container: string; cited: boolean; missing: string[]; duplicates: string[] }>;
  unknown: string[];
};
export type SpellMiss = { from: number; to: number; word: string };
export type BibHit = { key: string; author: string; year: string; title: string; entryType: string };
/** Verknüpfung zu einem Bereich einer Datendatei im Projekt (siehe Rust `core::daten`). */
export type DataLink = {
  file: string;
  sheet?: string;
  range?: string;
  header: boolean;
  format: { decimals?: number; decimalComma?: boolean; thousands: boolean; percent: boolean };
  fingerprint: string;
};
export type DataSheetPreview = { name: string; top: number; left: number; rows: number; columns: number; preview: string[][] };
export type DataInspection = { sheets: DataSheetPreview[]; warnings: string[]; hasOrigin: boolean };
export type DataExtract = { rows: string[][]; fingerprint: string; warnings: string[] };
export type DataLinkStatus = { state: "ok" | "changed" | "missing" | "error"; message: string; originNewer: boolean };

/** Zustand eines Fensters (F41) – von jedem Fenster gemeldet, für Verteilen und Fensterliste. */
export type WindowDoc = {
  label: string;
  path: string | null;
  slidesPath: string | null;
  name: string;
  /** unbenannt, unverändert, kein Folien-Editor offen → nimmt ein Dokument auf */
  empty: boolean;
  dirty: boolean;
  session: string;
  lastFocus: number;
  /** Meldung nach dem Abarbeiten bereitliegender Dateien (hebt die vorläufige Belegung auf) */
  settled?: boolean;
};
/** Neues Dokument in einem (neuen) Fenster: Vorlage bzw. Übernahme einer Sicherung (Schlüssel). */
export type NewDocumentRequest = { template: string | null; addon: string | null; recovery: string | null };
/** Was ein Fenster beim Start bzw. nach `open-files` öffnen soll (einmalig). */
export type StartFiles = { documents: string[]; addons: string[]; newDocument: NewDocumentRequest | null };

export type ExportResult = {
  latex: string;
  preamble: string;
  generatedPreamble: string;
  body: string;
  assets: EmbeddedAsset[];
  warnings: string[];
  missingPackages: string[];
  /** Zeilen [von, bis] je oberstem Block im fertigen `latex` ([0, 0] = kein Code) – für SyncTeX */
  blockLines: Array<[number, number]>;
  /** true: `blockLines` wurden im übergebenen `exactCode` geortet (nicht im Export) */
  blockLinesLocated?: boolean;
};

/** Klartext um die Schreibmarke im Block (je ≤ 40 Zeichen) und ihre Lage im Block (0..1) – Cursor-Sync */
export type CursorHint = { before: string; after: string; fraction: number };
/** Zielposition im Code (Zeile/Spalte ab 1, Spalte in UTF-16-Einheiten) */
export type CodeCursor = { line: number; column: number; quality: "exact" | "approx" | "block" };
/** Zielposition in der visuellen Ansicht; `inside` false: Zeile liegt außerhalb des Blocks */
export type BlockCursor = { block: number; hint: CursorHint; inside: boolean };

/** Stelle im PDF (Seite ab 0, bp ab links oben) */
export type PdfPoint = { page: number; x: number; y: number; height: number };

/** Notiz aus einem PDF (Rust `core::pdf_notes::PdfNote`); `x`/`y` in bp ab links oben (wie SyncTeX) */
export type PdfNote = {
  id: string;
  page: number;
  kind: "text" | "freeText" | "highlight" | "underline" | "strikeOut" | "squiggly" | "caret" | "ink" | "other";
  x: number;
  y: number;
  author: string;
  contents: string;
  modified: string;
  color: string;
  approximate: boolean;
  replies: PdfNote[];
};

export type PdfNotesFile = { notes: PdfNote[]; pageCount: number; truncated: boolean; fingerprints: string[] };

export type NoteLocation = { line: number | null; quality: "exact" | "approximate" | "none" };

export type SyncResult = {
  document: JSONContent;
  settings: DocumentSettings;
  customPreamble: string | null;
  warnings: string[];
  rawBlockCount: number;
  missingResources: string[];
  /** Zeilen [von, bis] je oberstem Block im übergebenen Code ([0, 0] = kein Code) – Cursor-Sync */
  blockLines: Array<[number, number]>;
};

export type TexMessage = {
  line: number | null;
  message: string;
  severity: "error" | "warning";
  /** Spalte (1-basiert) in der Zeile des Hauptdokuments */
  column?: number;
  /** Datei, in der die Meldung entstand (fehlt = Hauptdokument) */
  file?: string;
  /** Stabile Art der Meldung (siehe latex/texErrors.ts) */
  kind?: string;
  args?: string[];
  context?: string;
};
export type PageSize = { width: number; height: number };
/** `missingFiles`: fehlende TeX-Dateien – das PDF wurde trotzdem erzeugt (Nachladen anbieten). */
/** Überlange Zeile (`hbox`) bzw. zu volle Seite (`vbox`) aus dem TeX-Log */
export type LayoutIssue = { line: number | null; amount: number; kind: "hbox" | "vbox" };
/**
 * Merkt sich das letzte Ergebnis des Setzens im Fenster (`window.__visutexLastCompile`). Die Fensterprüfung
 * (scripts/test/e2e-bedienung.mjs) liest daraus PDF-Nummer und Fehler, ohne in die Oberfläche einzugreifen.
 */
function recordCompile(pending: Promise<CompileResult>): Promise<CompileResult> {
  const target = window as unknown as { __visutexLastCompile?: { pdfId: number | null; errors: string[]; at: number } };
  return pending.then(
    (result) => {
      if (result.pdfId != null) target.__visutexLastCompile = { pdfId: result.pdfId, errors: result.messages.filter((m) => m.severity === "error").map((m) => m.message), at: Date.now() };
      return result;
    },
    (failure: Partial<CompileFailure>) => {
      if (!failure.cancelled) target.__visutexLastCompile = { pdfId: null, errors: [failure.message ?? "Setzen fehlgeschlagen", ...(failure.messages ?? []).map((m) => m.message)], at: Date.now() };
      throw failure;
    },
  );
}

export type CompileResult = {
  pdfId: number;
  pages: PageSize[];
  messages: TexMessage[];
  durationMs: number;
  missingFiles?: string[];
  layoutIssues?: LayoutIssue[];
  /** Fingerabdruck je Seite (R3-8): gleiche Seiten muss die Vorschau nicht neu zeichnen */
  pageFingerprints?: string[];
};
/** Fund des Abgabe-Checks (Code + Detail, übersetzt in `ReviewPanel`) */
export type ReviewFinding = { severity: "error" | "warning" | "info"; code: string; detail: string; block: number | null };
/** Letztes Kompilieren für den Abgabe-Check */
export type ReviewCompileInfo = { errors: number; layoutIssues: LayoutIssue[]; blockLines: Array<[number, number]> };
/** `missingFiles`: TeX-Dateien, die weder im Bundle noch im Projekt gefunden wurden (z. B. `siunitx.sty`). */
export type CompileFailure = {
  message: string;
  messages: TexMessage[];
  log: string;
  missingFiles?: string[];
  /** Live-Setzen (R3-7): durch einen neueren Lauf ersetzt – keine Fehlermeldung zeigen */
  cancelled?: boolean;
};

export type Project = {
  format: "visutex-project";
  version: number;
  settings: DocumentSettings;
  document: JSONContent;
  customPreamble: string | null;
  lastMode: "visual" | "code";
  code: string | null;
};

export type FileStamp = { modifiedMs: number; size: number };

export type OpenedProject = {
  project: Project;
  root: string;
  path: string | null;
  kind: "visutex" | "tex";
  warnings: string[];
  missingFiles: string[];
  stamp: FileStamp | null;
  temporary: boolean;
  /** Per \input/\include eingebundene Teildateien (relativ zum Projektordner) */
  includedFiles: string[];
  /** Teildatei ohne Präambel: beim Speichern nur den Inhalt schreiben (fehlt bei älteren Antworten) */
  partial?: boolean;
};

export type SavedFile = {
  root: string;
  path: string;
  stamp: FileStamp | null;
  missingFiles: string[];
  /** beim Speichern angelegte Version (Projektdatei) */
  version?: VersionInfo | null;
  /** Version konnte nicht angelegt werden (Speichern hat geklappt) */
  versionError?: string | null;
  /** .tex wurde als UTF-8 gespeichert (ursprüngliche Kodierung kannte ein Zeichen nicht) */
  encodingChanged?: boolean;
};

export type LabelInfo = { label: string; kind: "heading" | "figure" | "table" | "equation" | "drawing" | "raw"; title: string };
export type OutlineEntry = { level: number; title: string; blockIndex: number };
export type PreviewLimit = { kind: "footnotes" | "floats" | "raw-blocks" | "includes" | "long-tables"; count: number };
export type Analysis = {
  labels: LabelInfo[];
  outline: OutlineEntry[];
  citationKeys: string[];
  acronyms: Array<{ key: string; short: string; long: string }>;
  glossary: Array<{ key: string; name: string; description: string }>;
  words: number;
  characters: number;
  duplicateLabels: string[];
  /** Gründe, warum die Seitenansicht nur eine Vorschau ist (K1) */
  previewLimits?: PreviewLimit[];
};

export type BibEntry = { key: string; entryType: string; title: string; author: string; year: string; container: string; raw: string };
export type BibMerge = { added: string[]; skipped: string[]; keys: string[] };

/** Per DOI/ISBN gefundene Quelle (Vorschlag, noch nicht in der .bib) */
export type FoundReference = { key: string; bibtex: string; title: string; author: string; year: string; container: string; source: "doi" | "isbn" };

/** Diagramm aus Daten (Modell wie `core::chart::Chart`) */
export type ChartKind = "line" | "bar" | "barh" | "scatter" | "area" | "pie";
export type Chart = {
  kind: ChartKind;
  title: string;
  xLabel: string;
  yLabel: string;
  /** Kopfzeile + Datenzeilen; erste Spalte = Kategorien bzw. x-Werte */
  data: string[][];
  legend: string;
  grid: boolean;
  /** Breite in cm */
  width: number;
  stacked: boolean;
  marks: boolean;
  smooth: boolean;
  decimalComma: boolean;
  /** Datendatei, aus der `data` stammt */
  source?: DataLink;
};

/** Version im Versionsverlauf (`created`: ms seit 1970; `name` leer = automatisch) */
export type VersionInfo = { id: string; created: number; name: string; words: number; size: number; files?: Record<string, string> };
/** Ablage des Verlaufs: in der Projektdatei bzw. für .tex-Dateien App-Daten / neben dem Dokument / eigener Ordner */
export type VersionStore =
  | { kind: "project"; path: string }
  | { kind: "file"; path: string; location: "app" | "beside" | "custom"; dir?: string };
export type DiffSegment = { text: string; changed: boolean };
export type DiffLine = { kind: "same" | "removed" | "added"; oldLine: number | null; newLine: number | null; segments: DiffSegment[] };
export type TextDiff = {
  identical: boolean;
  hunks: Array<{ lines: DiffLine[] }>;
  summary: { addedLines: number; removedLines: number; addedWords: number; removedWords: number };
};

export type ZoteroStatus = { running: boolean; betterBibtex: boolean; localApi: boolean; message: string };
export type ZoteroItem = { id: string; source: "bbt" | "local"; title: string; authors: string; year: string; itemType: string };

export type ImportedImage = { latexPath: string; convertedFrom: string | null; width: number | null; height: number | null };

export type Snippet = { id: string; name: string; group: string; kind: "inline" | "block" | "math" | "inlineMath" | "tikz"; latex: string };
/** `icon`: kurzer Text (≤ 4 Zeichen) oder Pfad zu einer SVG-Datei im Add-on (z. B. `icons/ohm.svg`) */
export type RibbonEntry = { group: string; label: string; icon: string; snippet: string };
export type AddonManifest = {
  id: string;
  name: string;
  version: string;
  author: string;
  description: string;
  texFiles: string[];
  preamble: string[];
  snippets: Snippet[];
  ribbon: RibbonEntry[];
  templates: Array<{ id: string; name: string; file: string }>;
  /** Symbol des Add-ons (SVG-Datei im Add-on, optional) */
  icon?: string;
  /** Add-ons mit Code (Plan R1 A.2): Befehle, Ereignisse, Einstellungsfelder */
  commands?: AddonCommandSpec[];
  events?: string[];
  settings?: AddonSettingSpec[];
};
/** Befehl eines Code-Add-ons (Manifest `commands`, `commands.register`; Plan R1 A.4.5) */
export type AddonCommandSpec = {
  id: string;
  title: string;
  group: string;
  /** kurzer Text oder Pfad zu einer SVG-Datei im Add-on */
  icon: string;
  places: Array<"ribbon" | "palette" | string>;
  mode: "visual" | "code" | "any" | string;
  /** Vorschlag für ein Tastenkürzel */
  shortcut?: string;
};
export type InstalledAddon = {
  manifest: AddonManifest;
  enabled: boolean;
  builtin: boolean;
  path: string;
  /** Das Add-on bringt Programmcode mit (`run`) */
  hasCode: boolean;
  /** Der Code darf laufen – nach der Installation immer aus (Vorgabe: nein) */
  codeEnabled: boolean;
  /** Entwicklermodus (Protokollmitschnitt, absolute Befehlspfade, kein automatischer Neustart) */
  devMode?: boolean;
  /** Aus dem Ordner in `VISUTEX_ADDON_DEV` geladen */
  fromEnv?: boolean;
  /** SVG-Symbole: Pfad im Add-on → data:-URL (geprüft) */
  icons: Record<string, string>;
};
/** Benötigte Laufzeit eines Code-Add-ons; `found`: im PATH gefunden (nur nachgesehen, nichts gestartet) */
export type AddonRequirementPreview = { name: string; command: string; hint: string; found: boolean };
/** Unterschiede eines Updates zur installierten Fassung */
export type AddonCodeChanges = { previousHadCode: boolean; commandChanged: boolean; newCommands: string[]; newEvents: string[] };
/** Was ein Code-Add-on ausführen würde (Sicherheitsabfrage vor der Installation) */
export type AddonCodePreview = {
  apiVersion: string;
  start: "onActivate" | "onCommand" | string;
  cwd: "addon" | "data" | string;
  platforms: string[];
  /** läuft auf diesem Rechner */
  thisPlatform: boolean;
  /** Startbefehl dieser Plattform im Klartext */
  command: string;
  requires: AddonRequirementPreview[];
  commands: Array<{ id: string; title: string; group: string }>;
  events: string[];
  settings: Array<{ key: string; type: string; label: string }>;
  /** Dateien mit Ausführungsrecht und Startdateien */
  executables: string[];
  changes: AddonCodeChanges | null;
};
/** Inhalt eines Add-ons vor der Installation (Sicherheitsabfrage) */
export type AddonPreview = {
  manifest: AddonManifest;
  icons: Record<string, string>;
  fileCount: number;
  size: number;
  installedVersion: string | null;
  installedBuiltin: boolean;
  /** liegt schon im Add-on-Ordner (wird nur geprüft) */
  inPlace: boolean;
  /** nur bei Add-ons mit Programmcode */
  code: AddonCodePreview | null;
};
/** Ordner im Add-on-Ordner, der nicht geladen werden kann */
export type AddonProblem = { folder: string; error: string };
/** Zustand des Prozesses eines Code-Add-ons (Supervisor, Plan R1 A.5.3/A.6; Ereignis `addon-status`) */
export type AddonRunState = "stopped" | "starting" | "running" | "stopping" | "failed";
export type AddonReasonKind =
  | "user" | "disabled" | "update" | "removed" | "appExit" | "selfExit" | "crashed" | "spawnFailed"
  | "requirement" | "platform" | "initTimeout" | "initFailed" | "incompatible" | "hung" | "flooding" | "overflow";
/** Statuszeilen-Eintrag bzw. Fortschrittszeile eines Code-Add-ons (Plan R1 A.4.7; Ereignis `addon-ui`) */
export type AddonUiItem = {
  addonId: string;
  addonName: string;
  kind: "status" | "progress";
  id: string;
  text: string;
  tooltip?: string;
  level: "info" | "warning" | "error";
  command?: string;
  /** nur in diesem Fenster (Fortschritt mit Fenster) */
  window?: string;
};
/** Einstellungsfeld eines Add-ons (Manifest `settings`, auch Felder von `ui.input`) */
export type AddonSettingSpec = {
  key: string;
  type: "string" | "number" | "boolean" | "choice" | "secret";
  label: string;
  default: unknown;
  min?: number;
  max?: number;
  choices?: string[];
};
export type AddonRuntimeStatus = {
  id: string;
  name: string;
  state: AddonRunState;
  reasonKind?: AddonReasonKind;
  /** Klartext zum Grund (Deutsch, aus Rust) */
  reason?: string;
  start: "onActivate" | "onCommand" | string;
  pid?: number;
  /** seit (ms seit 1970) */
  since: number;
  exitCode?: number;
  signal?: number;
  /** automatische Neustarts in den letzten 10 Minuten */
  restarts: number;
  /** geplanter automatischer Neustart (ms seit 1970) */
  restartAt?: number;
  /** Add-on schreibt Text auf stdout (Hinweis: stderr verwenden) */
  garbageHint: boolean;
  /** offene Anfragen VisuTeX → Add-on und Alter der ältesten (ms) */
  pendingRequests: number;
  oldestRequestMs?: number;
  openIncoming: number;
  devMode: boolean;
};
export type TemplateInfo = { id: string; name: string; description: string; source: string };

export type AppInfo = {
  version: string;
  bundle: { kind: "embedded" | "embedded+online" | "online"; embeddedPath: string | null; fileCount: number | null };
  availableFonts: string[];
  /** Testversion mit lokalem Update-Feed (Feature `update-testfeed`) */
  updateTestfeed?: boolean;
};

export type MissingResource = { command: string; path: string };

/** Skizzier-Werkzeug: Symbole aller CircuiTikZ-Bauteile und TikZ-Formen. */
export type SketchSymbol = {
  id: string;
  kind: "bipole" | "node" | "shape";
  category: string;
  de: string;
  en: string;
  image: string;
  ox: number;
  oy: number;
  w: number;
  h: number;
  anchors: Array<[string, number, number]>;
};
export type SketchCatalog = {
  pxPerCm: number;
  categories: Array<{ key: string; de: string; en: string }>;
  symbols: SketchSymbol[];
  arrowTips: string[];
  lineWidths: string[];
  dashPatterns: string[];
  fontSizes: string[];
};

/** Folien-Editor: Beamer-Export (Rust) und Bild als data:-URL. */
export type SlidesLatex = { latex: string; assets: EmbeddedAsset[]; warnings: string[] };
export type SlideImage = { src: string; width: number | null; height: number | null };

/** Einstellungen der TeX-Engine (aus den App-Optionen, in Rust gespeichert). */
export type TexOptions = { allowOnline: boolean; packageCacheDir: string | null; bundlePath: string | null };

export type SystemCheckItem = {
  id: "engine" | "bundle" | "packages" | "cache" | "data" | "fonts" | "webview" | "zotero";
  name: string;
  /** ok | warning | error | info */
  status: "ok" | "warning" | "error" | "info";
  detail: string;
  /** Vorgeschlagene Lösung: choose-bundle | choose-package-dir | enable-online */
  action: "choose-bundle" | "choose-package-dir" | "enable-online" | null;
};

export type SystemCheck = { items: SystemCheckItem[]; packageCacheDir: string; bundlePath: string | null; os: string };

/** Vorschau eines Roh-LaTeX-Blocks (PNG als data:-URL) oder Fehler. */
/** `fullPage`: ganze Seite samt Rändern (Titelseite), nicht beschnitten. */
export type BlockPreview = { image: string | null; error: string | null; fullPage?: boolean };
/** Wie LaTeX aufgelöstes Bild (Unterordner, \graphicspath, ohne Endung, PDF). */
export type ResolvedImage = {
  file: string | null;
  relative: string | null;
  dataUrl: string | null;
  kind: "image" | "pdf" | "eps" | "missing";
};

/** Läuft die Oberfläche innerhalb von Tauri (und nicht im reinen Browser)? */
export const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

/** Fehlertext aus einem abgelehnten invoke (String oder Objekt mit message). */
export function errorText(error: unknown): string {
  if (typeof error === "string") return error;
  if (error && typeof error === "object" && "message" in error) return String((error as { message: unknown }).message);
  return String(error);
}

/** Aufruf eines Rust-Commands (im reinen Browser: Entwicklungs-Mock). */
function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  if (isTauri) return invoke<T>(command, args);
  return import("./devMock").then((mock) => mock.mockInvoke(command, args) as Promise<T>);
}

/** Einrichtung (Installation der heruntergeladenen EXE). */
export type SetupState = { mode: "installed" | "portable"; installDir: string | null; desktopShortcut: boolean; startMenu: boolean; autostart: boolean };
export type SetupStatus = {
  version: string;
  platform: "windows" | "linux" | "macos";
  currentExe: string;
  defaultDir: string;
  state: SetupState | null;
  runningInstalled: boolean;
  packaged: boolean;
  showSetup: boolean;
  uninstallRequested: boolean;
  /** Testmodus (nur Debug-Builds) */
  sandbox: boolean;
};
export type InstallOptions = { dir: string; desktopShortcut: boolean; startMenu: boolean; autostart: boolean };
export type UpdateAsset = { name: string; url: string; size: number; digest: string };
export type PackageDownload = { path: string; command: string };
export type UpdateInfo = { current: string; latest: string; newer: boolean; prerelease: boolean; page: string; notes: string; asset: UpdateAsset | null };

export const api = {
  appInfo: (allowOnline: boolean) => call<AppInfo>("app_info", { allowOnline }),
  setTexOptions: (options: TexOptions) => call<void>("set_tex_options", { options }),
  systemCheck: () => call<SystemCheck>("system_check"),

  exportDocument: (
    document: JSONContent,
    settings: DocumentSettings,
    customPreamble: string | null,
    exactCode?: string | null,
    /** Teildatei ohne Präambel: Änderungen als \chadded usw. (siehe `core::partial_file`) */
    partial?: boolean,
  ) => call<ExportResult>("export_document", { document, settings, customPreamble, exactCode: exactCode ?? null, partial: partial ?? false }),
  /** Zu speichernder Inhalt einer Teildatei: Körper ohne die erzeugte Präambel (`partial` = false: eigene Präambel, ganzes Dokument). */
  partialFileText: (latex: string, generatedPreamble: string) =>
    call<{ text: string; partial: boolean }>("partial_file_text", { latex, generatedPreamble }),
  cursorToCode: (code: string, blockLines: Array<[number, number]>, block: number, hint: CursorHint) =>
    call<CodeCursor>("cursor_to_code", { code, blockLines, block, hint }),
  cursorToBlock: (code: string, blockLines: Array<[number, number]>, line: number, column: number) =>
    call<BlockCursor | null>("cursor_to_block", { code, blockLines, line, column }),
  codeToDocument: (args: {
    code: string;
    settings: DocumentSettings;
    generatedPreamble: string | null;
    customPreamble: string | null;
    projectRoot: string | null;
    /** Blockzeilen im Code orten (nur der Moduswechsel braucht sie; kostet einen zweiten Export) */
    locateBlocks?: boolean;
  }) => call<SyncResult>("code_to_document", args),
  analyzeDocument: (document: JSONContent) => call<Analysis>("analyze_document", { document }),
  checkResources: (latex: string, projectRoot: string | null) =>
    call<MissingResource[]>("check_resources", { latex, projectRoot }),

  /** Abgabe-Check; `compile` = letztes Kompilieren (null: noch nicht kompiliert) */
  reviewDocument: (document: JSONContent, projectRoot: string | null, bibliography: string, compile: ReviewCompileInfo | null, language: string) =>
    call<ReviewFinding[]>("review_document", { document, projectRoot, bibliography, compile, language }),
  /** Doppelklick ins PDF → Zeile im kompilierten Dokument (SyncTeX) */
  synctexToSource: (pdfId: number, page: number, x: number, y: number) => call<number | null>("synctex_to_source", { pdfId, page, x, y }),
  /** Zeile im kompilierten Dokument → Stelle im PDF (SyncTeX) */
  synctexToPdf: (pdfId: number, line: number) => call<PdfPoint | null>("synctex_to_pdf", { pdfId, line }),
  /** PDF-Notizen (R2.3) aus einem kommentierten PDF lesen */
  pdfNotesRead: (path: string) => call<PdfNotesFile>("pdf_notes_read", { path }),
  /** PDF-Notizen über SyncTeX der Kompilierung `pdfId` Zeilen zuordnen (je Anker eine Antwort) */
  pdfNotesLocate: (pdfId: number, fingerprints: string[], anchors: Array<{ page: number; x: number; y: number }>) =>
    call<NoteLocation[]>("pdf_notes_locate", { pdfId, fingerprints, anchors }),
  compileDocument: (latex: string, projectRoot: string | null, assets: EmbeddedAsset[], allowOnline: boolean) =>
    recordCompile(call<CompileResult>("compile_document", { latex, projectRoot, assets, allowOnline })),
  /** Live-Setzen (R3-7): bricht den vorigen Live-Lauf dieses Fensters ab (der endet mit `cancelled`) */
  liveCompile: (latex: string, projectRoot: string | null, assets: EmbeddedAsset[], allowOnline: boolean, seq: number) =>
    recordCompile(call<CompileResult>("live_compile", { latex, projectRoot, assets, allowOnline, seq })),
  renderPdfPage: async (pdfId: number, page: number, scale: number): Promise<Blob> => {
    const bytes = await call<ArrayBuffer>("render_pdf_page", { pdfId, page, scale });
    return new Blob([bytes], { type: "image/png" });
  },
  renderPdfPageSvg: (pdfId: number, page: number) => call<string>("render_pdf_page_svg", { pdfId, page }),
  savePdf: (pdfId: number, path: string) => call<void>("save_pdf", { pdfId, path }),
  renderTikz: (code: string, environment: string, options: string, allowOnline: boolean) =>
    call<string>("render_tikz", { code, environment, options, allowOnline }),
  renderLatexPreviews: (preamble: string, blocks: string[], projectRoot: string | null, allowOnline: boolean) =>
    call<BlockPreview[]>("render_latex_previews", { preamble, blocks, projectRoot, allowOnline }),
  resolveImage: (projectRoot: string, path: string, preamble: string | null) =>
    call<ResolvedImage>("resolve_image", { projectRoot, path, preamble }),
  preambleMacros: (preamble: string) => call<MacroDef[]>("preamble_macros", { preamble }),
  /** Signaturen eigener/unbekannter Befehle (Präambel, Katalog, Nutzung) */
  commandSignatures: (preamble: string, document: unknown, addonIds: string[] = []) =>
    call<CommandSignature[]>("command_signatures", { preamble, document, addonIds }),
  /** Aufruf in Argument-Spannen zerlegen; null = nicht zerlegbar (Code-Dialog) */
  parseInvocation: (latex: string, preamble: string, document: unknown = null) =>
    call<ParsedInvocation | null>("parse_invocation", { latex, preamble, document }),
  /** Nur geänderte Argumente ersetzen, Rest zeichengleich */
  replaceArgs: (latex: string, preamble: string, changes: ArgChange[], document: unknown = null) =>
    call<string>("replace_args", { latex, preamble, document, changes }),
  /** Original flicken: ganzes Dokument im bearbeiteten Zustand + Index des Blocks; liefert den Block mit angepasstem Originalcode und neuem Schlüssel (patched=false: normaler Neuaufbau) */
  patchBlockSource: (document: unknown, blockIndex: number, oldFragment: string, newFragment: string, settings: unknown, customPreamble: string | null) =>
    call<{ block: unknown; patched: boolean }>("patch_block_source", { document, blockIndex, oldFragment, newFragment, settings, customPreamble }),
  sketchToLatex: (sketch: Sketch) => call<{ code: string; environment: string }>("sketch_to_latex", { sketch }),
  sketchFromCode: (code: string) => call<Sketch | null>("sketch_from_code", { code }),
  sketchCatalog: () => call<SketchCatalog>("sketch_catalog"),
  /** Diagramm → Inhalt eines tikzpicture (pgfplots), Modell als erste Kommentarzeile */
  chartToLatex: (chart: Chart) => call<string>("chart_to_latex", { chart }),
  chartFromCode: (code: string) => call<Chart | null>("chart_from_code", { code }),
  /** Literaturansicht (Duplikate, fehlende Felder, Verwendung) */
  bibReport: (projectRoot: string, file: string, cited: string[]) => call<LiteratureReport>("bib_report", { projectRoot, file, cited }),
  /** Serienbriefe: je Zeile der Datendatei ein PDF in `folder` */
  serialExport: (request: {
    document: JSONContent;
    settings: DocumentSettings;
    customPreamble: string | null;
    projectRoot: string | null;
    data: string;
    folder: string;
    allowOnline: boolean;
  }) => call<{ written: number; failed: string[]; cancelled: boolean }>("serial_export", { request }),
  cancelSerial: () => call<void>("serial_cancel", {}),
  onSerialProgress: (handler: (progress: { done: number; total: number }) => void) =>
    isTauri ? getCurrentWebviewWindow().listen<{ done: number; total: number }>("serial-progress", (event) => handler(event.payload)) : Promise.resolve(() => undefined),
  /** Handzettel zur Präsentation als PDF speichern */
  slidesHandout: (deck: SlideDeck, perPage: number, notes: boolean, path: string, allowOnline: boolean) =>
    call<void>("slides_handout", { deck, perPage, notes, path, allowOnline }),
  /** HTML, Markdown bzw. EPUB schreiben; Ergebnis: Hinweise */
  exportWeb: (request: {
    path: string;
    format: "html" | "md" | "epub";
    document: JSONContent;
    settings: DocumentSettings;
    customPreamble: string | null;
    projectRoot: string | null;
    math: Record<string, string>;
    modified: string;
  }) => call<string[]>("export_web", { export: request }),
  /** Rechtschreibung (Wörterbücher vom System) */
  spellCheck: (texts: string[], language: string, projectRoot: string | null) =>
    call<{ available: boolean; blocks: SpellMiss[][] }>("spell_check", { texts, language, projectRoot }),
  spellSuggest: (word: string, language: string) => call<string[]>("spell_suggest", { word, language }),
  spellAddWord: (word: string, projectRoot: string | null) => call<void>("spell_add_word", { word, projectRoot }),
  spellAddDictionary: (path: string) => call<string>("spell_add_dictionary", { path }),
  /** Zitatsuche beim Tippen (Literaturdatei im Projekt) */
  bibSearch: (projectRoot: string, file: string, query: string) => call<BibHit[]>("bib_search", { projectRoot, file, query }),
  /** Verknüpfte Daten: Datei ins Projekt übernehmen (Ergebnis: relativer Pfad) */
  dataLinkFile: (projectRoot: string, source: string) => call<string>("data_link_file", { projectRoot, source }),
  dataInspect: (projectRoot: string, file: string, language: string) => call<DataInspection>("data_inspect", { projectRoot, file, language }),
  dataExtract: (projectRoot: string, link: DataLink, language: string) => call<DataExtract>("data_extract", { projectRoot, link, language }),
  dataLinksStatus: (projectRoot: string, links: DataLink[], language: string) =>
    call<DataLinkStatus[]>("data_links_status", { projectRoot, links, language }),
  dataRefreshFromOriginal: (projectRoot: string, file: string) => call<void>("data_refresh_from_original", { projectRoot, file }),
  /** Tabelle aus eingefügtem Text (Excel, CSV mit ; oder ,) */
  chartParseTable: (text: string) => call<string[][]>("chart_parse_table", { text }),
  /** Versionsverlauf eines gespeicherten Dokuments (neueste zuerst) */
  historyList: (store: VersionStore) => call<VersionInfo[]>("history_list", { store }),
  historyLocation: (store: VersionStore) => call<string>("history_location", { store }),
  /** Version anlegen; null, wenn sich seit der letzten nichts geändert hat */
  historySnapshot: (store: VersionStore, latex: string, name: string | null, root: string | null) =>
    call<VersionInfo | null>("history_snapshot", { store, latex, name, root }),
  historyRead: (store: VersionStore, id: string) => call<string>("history_read", { store, id }),
  /** Bilder/Literatur einer Version zurück in den Projektordner (nur abweichende) */
  historyRestoreFiles: (store: VersionStore, id: string, root: string) => call<string[]>("history_restore_files", { store, id, root }),
  historyRename: (store: VersionStore, id: string, name: string) => call<VersionInfo>("history_rename", { store, id, name }),
  historyDelete: (store: VersionStore, id: string) => call<void>("history_delete", { store, id }),
  /** LaTeX-Projekt als ZIP (für Overleaf/andere Editoren); gibt fehlende Dateien zurück */
  exportLatexZip: (path: string, latex: string, assets: EmbeddedAsset[], sourceRoot: string | null) =>
    call<string[]>("export_latex_zip", { path, latex, assets, sourceRoot }),
  /** Word-Dokument (.docx) als neues, ungespeichertes Dokument öffnen */
  importDocx: (path: string) => call<OpenedProject>("import_docx", { path }),
  /** Als Word-Dokument (.docx) exportieren; liefert Hinweise zu nicht übernommenen Inhalten */
  exportDocx: (request: {
    path: string;
    document: unknown;
    settings: DocumentSettings;
    customPreamble: string | null;
    projectRoot: string | null;
    options: { includeComments: boolean; includeChanges: boolean };
    allowOnline: boolean;
  }) => call<string[]>("export_docx", request),
  /** Kopie der Projektdatei: ohne Verlauf bzw. als reines LaTeX-ZIP (target null: temporär zum Teilen) */
  projectCopy: (path: string, target: string | null, keepVersions: boolean, keepMeta: boolean) =>
    call<string>("project_copy", { path, target, keepVersions, keepMeta }),
  /** Zwei Fassungen vergleichen (Zeilen und Wörter) */
  compareTexts: (oldText: string, newText: string) => call<TextDiff>("compare_texts", { old: oldText, new: newText }),
  setupStatus: () => call<SetupStatus>("setup_status"),
  setupInstall: (options: InstallOptions) => call<string>("setup_install", { options }),
  setupUsePortable: () => call<void>("setup_use_portable"),
  setupSetAutostart: (enabled: boolean) => call<void>("setup_set_autostart", { enabled }),
  setupUninstall: () => call<void>("setup_uninstall"),
  updateCheck: () => call<UpdateInfo>("update_check"),
  /** Gespeicherte Datei teilen (Windows: Teilen-Fenster, Linux: E-Mail mit Anhang); liefert den Dateinamen */
  shareFile: (path: string) => call<string>("share_file", { path }),
  // Nur der Dateiname geht an Rust; URL, Größe und Prüfsumme stammen aus der letzten Update-Prüfung.
  updateInstall: (asset: UpdateAsset) => call<void>("update_install", { name: asset.name }),
  updatePackage: (asset: UpdateAsset) => call<PackageDownload>("update_download_package", { name: asset.name }),
  updateOpenPackage: () => call<void>("update_open_package"),
  onUpdateProgress: (handler: (progress: { loaded: number; total: number }) => void) =>
    isTauri ? listen<{ loaded: number; total: number }>("update-progress", (event) => handler(event.payload)) : Promise.resolve(() => undefined),
  /** Fortschritt des Kompilierens – nur Meldungen an dieses Fenster (F41) */
  onCompileProgress: (handler: (text: string) => void) =>
    isTauri ? getCurrentWebviewWindow().listen<string>("compile-progress", (event) => handler(event.payload)) : Promise.resolve(() => undefined),
  /** Word-Export: Stand beim Setzen der LaTeX-Inhalte als Bild (nur dieses Fenster) */
  /** Laufenden Word-Export dieses Fensters abbrechen (wirkt nach der gerade gesetzten Gruppe). */
  cancelDocxExport: () => call<void>("cancel_docx_export", {}),
  onDocxProgress: (handler: (progress: { done: number; total: number }) => void) =>
    isTauri ? getCurrentWebviewWindow().listen<{ done: number; total: number }>("docx-progress", (event) => handler(event.payload)) : Promise.resolve(() => undefined),
  /** Aufforderung (an alle Fenster), die Sicherung sofort zu schreiben – vor Update/Deinstallation */
  onFlushRequest: (handler: () => void) =>
    isTauri ? listen("flush-recovery", () => handler()) : Promise.resolve(() => undefined),
  /** Sicherung dieses Fensters ist geschrieben */
  reportFlushed: (label: string) => (isTauri ? emit("recovery-flushed", label) : Promise.resolve()),
  /** Alle Fenster ihre Sicherung schreiben lassen; wartet auf alle `labels` bzw. höchstens `timeoutMs`. */
  flushAllWindows: async (labels: string[], timeoutMs: number) => {
    if (!isTauri) return;
    const pending = new Set(labels);
    let unlisten: (() => void) | undefined;
    await new Promise<void>((resolve) => {
      const timer = window.setTimeout(resolve, timeoutMs);
      void listen<string>("recovery-flushed", (event) => {
        pending.delete(event.payload);
        if (pending.size === 0) {
          window.clearTimeout(timer);
          resolve();
        }
      })
        .then((handler) => {
          unlisten = handler;
          return emit("flush-recovery");
        })
        .catch(() => resolve());
    });
    unlisten?.();
  },
  /** Für dieses Fenster liegen Dateien bereit (Doppelklick bei laufender App) → `startupFiles` */
  onOpenFiles: (handler: () => void) =>
    isTauri ? getCurrentWebviewWindow().listen("open-files", () => handler()) : Promise.resolve(() => undefined),

  newProject: (template: string | null, addon: string | null, language: string | null = null) =>
    call<OpenedProject>("new_project", { template, addon, language }),
  loadProject: (path: string) => call<OpenedProject>("load_project", { path }),
  /** Projektdatei (.visutex) speichern – mit `latex` als Container (LaTeX + Projektdateien + Verlauf) */
  saveProject: (
    path: string,
    project: Project,
    sourceRoot: string | null,
    latex: string | null = null,
    versions: { include: boolean; name?: string | null } | null = null,
    previousPath: string | null = null,
  ) => call<SavedFile>("save_project", { path, project, sourceRoot, latex, versions, previousPath }),
  exportTex: (path: string, latex: string, assets: EmbeddedAsset[], sourceRoot: string | null) =>
    call<SavedFile>("export_tex", { path, latex, assets, sourceRoot }),
  fileStamp: (path: string) => call<FileStamp | null>("file_stamp", { path }),
  readTextFile: (path: string) => call<string>("read_text_file", { path }),
  allowProjectDir: (root: string) => call<void>("allow_project_dir", { root }),

  importImage: (source: string, projectRoot: string) => call<ImportedImage>("import_image", { source, projectRoot }),
  importImageData: (dataUrl: string, projectRoot: string) =>
    call<ImportedImage>("import_image_data", { dataUrl, projectRoot }),

  readBib: (projectRoot: string, file: string) => call<BibEntry[]>("read_bib", { projectRoot, file }),
  addBibEntries: (projectRoot: string, file: string, bibtex: string) =>
    call<BibMerge>("add_bib_entries", { projectRoot, file, bibtex }),
  zoteroStatus: () => call<ZoteroStatus>("zotero_status"),
  zoteroSearch: (query: string) => call<ZoteroItem[]>("zotero_search", { query }),
  /** Literatur per DOI/ISBN nachschlagen (Internet) */
  lookupReference: (input: string, projectRoot: string | null, file: string) => call<FoundReference>("lookup_reference", { input, projectRoot, file }),
  zoteroImport: (ids: string[], source: string, projectRoot: string, file: string) =>
    call<BibMerge>("zotero_import", { ids, source, projectRoot, file }),

  addonsList: () => call<InstalledAddon[]>("addons_list"),
  addonsInstall: (path: string) => call<AddonManifest>("addons_install", { path }),
  /** `deleteData`: auch Einstellungen und Daten des Add-ons (addons-data/<id>/) löschen – Vorgabe nein */
  addonsRemove: (id: string, deleteData = false) => call<void>("addons_remove_with_data", { id, deleteData }),
  /** Code eines Add-ons erlauben bzw. sperren (Code-Add-ons sind nach der Installation aus) */
  addonsSetCodeEnabled: (id: string, enabled: boolean) => call<void>("addons_set_code_enabled", { id, enabled }),
  addonsSetEnabled: (id: string, enabled: boolean) => call<void>("addons_set_enabled", { id, enabled }),
  addonsSave: (manifest: AddonManifest, newFiles: Array<{ source: string; target: string }>) =>
    call<AddonManifest>("addons_save", { manifest, newFiles }),
  addonsExport: (id: string, path: string) => call<void>("addons_export", { id, path }),
  addonsIconPreview: (path: string) => call<string>("addons_icon_preview", { path }),
  addonsInspect: (path: string) => call<AddonPreview>("addons_inspect", { path }),
  addonsProblems: () => call<AddonProblem[]>("addons_problems"),
  addonsOpenFolder: () => call<void>("addons_open_folder"),
  // Add-ons mit Code: Prozesse (Supervisor, AD-4). Schalter: addonsSetCodeEnabled/addonsSetEnabled starten bzw. beenden.
  /** Zustand aller Code-Add-ons (auch ausgeschalteter) */
  addonsRuntimeStatus: () => call<AddonRuntimeStatus[]>("addons_runtime_status"),
  /** Von Hand neu starten (setzt die Neustart-Grenze zurück) */
  addonsRestart: (id: string) => call<void>("addons_restart", { id }),
  /** Letzte Zeilen des Add-on-Protokolls (Vorgabe 1000, höchstens 5000) */
  addonsLog: (id: string, lines = 1000) => call<string[]>("addons_log", { id, lines }),
  /** Beenden, ohne auszuschalten (z. B. bei einem hängenden Befehl) */
  addonsStop: (id: string) => call<void>("addons_stop", { id }),
  /** Entwicklermodus schalten (ein laufendes Add-on startet neu) */
  addonsSetDevMode: (id: string, enabled: boolean) => call<void>("addons_set_dev_mode", { id, enabled }),
  /** Daten-Ordner (`addons-data/<id>/`) bzw. Protokollordner im Dateimanager öffnen */
  addonsOpenDataFolder: (id: string) => call<void>("addons_open_data_folder", { id }),
  addonsOpenLogFolder: () => call<void>("addons_open_log_folder"),
  /** Dynamische Befehle (`commands.register`) aller laufenden Add-ons; Änderungen: `onAddonCommands` */
  addonsDynamicCommands: () => call<Array<{ addonId: string; commands: AddonCommandSpec[] }>>("addons_dynamic_commands"),
  onAddonCommands: (handler: (change: { addonId: string; commands: AddonCommandSpec[] }) => void) =>
    isTauri ? listen<{ addonId: string; commands: AddonCommandSpec[] }>("addon-commands", (event) => handler(event.payload)) : Promise.resolve(() => undefined),
  /** Laufenden Befehl abbrechen (`$/cancelRequest`); `runId` wie bei `addonsRunCommand` */
  addonsCancelCommand: (runId: string) => call<boolean>("addons_cancel_command", { runId }),
  /** Zustandswechsel eines Code-Add-ons (an alle Fenster) */
  onAddonStatus: (handler: (status: AddonRuntimeStatus) => void) =>
    isTauri ? listen<AddonRuntimeStatus>("addon-status", (event) => handler(event.payload)) : Promise.resolve(() => undefined),
  // Add-ons mit Code: Fenster-Seite der Host-API (Plan R1, Vertrag A.4.2b; src/addons/hostBridge.ts)
  /** Antwort auf eine `addon-request` (nur dieses Fenster darf antworten) */
  addonRespond: (requestId: string, payload: AddonPayload) => call<void>("addon_respond", { requestId, payload }),
  /** Eine eigene offene Anfrage aufgeben (Ergebnis `Cancelled` für das Add-on) */
  addonCancel: (requestId: string) => call<void>("addon_cancel", { requestId }),
  /** Dieses Fenster nimmt Add-on-Anfragen an (`true`) bzw. nicht mehr */
  addonHostReady: (ready: boolean) => call<void>("addon_host_ready", { ready }),
  /** Nur Entwicklung: eine Add-on-Methode (`document.*`, `selection.*`) ohne Add-on gegen dieses Fenster auslösen */
  addonDevRequest: (method: string, params: Record<string, unknown> = {}) => call<unknown>("addon_dev_request", { method, params }),
  onAddonRequest: (handler: (request: AddonRequest) => void) =>
    isTauri ? getCurrentWebviewWindow().listen<AddonRequest>("addon-request", (event) => handler(event.payload)) : Promise.resolve(() => undefined),
  onAddonCancel: (handler: (requestId: string) => void) =>
    isTauri ? getCurrentWebviewWindow().listen<{ requestId: string }>("addon-cancel", (event) => handler(event.payload.requestId)) : Promise.resolve(() => undefined),
  /** Ereignis an die Add-ons, die es abonniert haben (Plan R1 A.4.6; Rust setzt das Fenster ein) */
  addonEmitEvent: (event: string, params: Record<string, unknown> = {}) => call<void>("addon_emit_event", { event, params }),
  /** Sprache und Farbschema der App für `app.info`/`initialize` der Add-ons */
  addonsSetAppPrefs: (locale: string, theme: "light" | "dark") => call<void>("addons_set_app_prefs", { locale, theme }),
  /** Ansicht und Projektordner dieses Fensters (für `window.list` der Add-ons) */
  addonWindowView: (mode: "visual" | "code", projectRoot: string | null) => call<void>("addon_window_view", { mode, projectRoot }),
  /** Statuszeilen-Einträge und Fortschritt aller Add-ons */
  addonUiItems: () => call<AddonUiItem[]>("addon_ui_items"),
  onAddonUi: (handler: (items: AddonUiItem[]) => void) =>
    isTauri ? listen<AddonUiItem[]>("addon-ui", (event) => handler(event.payload)) : Promise.resolve(() => undefined),
  /** Klick auf einen Statuszeilen-Eintrag: dessen Befehl ausführen */
  addonStatusClick: (addonId: string, itemId: string) => call<void>("addon_status_click", { addonId, itemId }),
  /** Befehl eines Code-Add-ons in diesem Fenster ausführen (Ergebnis des Add-ons) */
  addonsRunCommand: (addonId: string, command: string, runId?: string) => call<unknown>("addons_run_command", { addonId, command, runId }),
  /** Einstellungen eines Code-Add-ons (Schema und Werte) für die Verwaltung */
  addonsSettingsGet: (id: string) => call<{ schema: AddonSettingSpec[]; values: Record<string, unknown> }>("addons_settings_get", { id }),
  addonsSettingsSet: (id: string, values: Record<string, unknown>) => call<Record<string, unknown>>("addons_settings_set", { id, values }),
  /** Für dieses Fenster bereitliegende Dateien (Doppelklick auf .vtxaddon, .visutex …), einmalig */
  startupFiles: () => call<StartFiles>("startup_files"),
  /** Zustand dieses Fensters melden */
  windowReport: (doc: WindowDoc) => call<void>("window_report", { doc }),
  /** „Öffnen“/„Neu“: "here" = dieses Fenster öffnet selbst, sonst Label des übernehmenden Fensters */
  openDocuments: (paths: string[], newDocument: NewDocumentRequest | null) => call<string>("open_documents", { paths, newDocument }),
  windowNew: () => call<string>("window_new"),
  windowsList: () => call<WindowDoc[]>("windows_list"),
  windowFocus: (label: string) => call<void>("window_focus", { label }),
  windowsSideBySide: (left: string, right: string) => call<void>("windows_side_by_side", { left, right }),
  templatesList: () => call<TemplateInfo[]>("templates_list"),

  slidesToLatex: (deck: SlideDeck) => call<SlidesLatex>("slides_to_latex", { deck }),
  slidesLoad: (path: string) => call<SlideDeck>("slides_load", { path }),
  /** SVG-Datei als TikZ-Zeichnung (Optionen, Code, Größe, Hinweise zu Vereinfachungen) */
  svgToTikz: (path: string) => call<{ options: string; code: string; widthMm: number; heightMm: number; warnings: string[] }>("svg_to_tikz", { path }),
  /** Beamer-Dokument als Präsentation (None: kein Beamer-Dokument mit Folien) */
  beamerProbe: (path: string) => call<SlideDeck | null>("beamer_probe", { path }),
  slidesSave: (path: string, deck: SlideDeck) => call<FileStamp | null>("slides_save", { path, deck }),
  slidesReadImage: (path: string) => call<SlideImage>("slides_read_image", { path }),
  slidesCompile: (deck: SlideDeck, allowOnline: boolean) => call<CompileResult>("slides_compile", { deck, allowOnline }),
};

/** URL einer absoluten Datei für <img> (Tauri-Asset-Protokoll). */
export function fileUrl(path: string): string {
  return path ? convertFileSrc(path) : "";
}

/** URL einer Projektdatei für <img> (Tauri-Asset-Protokoll); leer für nicht relative Pfade. */
export function projectFileUrl(root: string | null, relative: string): string {
  if (!root || !relative || !isProjectRelativePath(relative)) return "";
  const separator = root.includes("\\") ? "\\" : "/";
  const path = `${root.replace(/[\\/]+$/, "")}${separator}${relative.replace(/[\\/]/g, separator)}`;
  return convertFileSrc(path);
}

