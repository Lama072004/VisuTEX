/**
 * VisuTeX – Hauptfenster.
 *
 * Die Logik (LaTeX-Export/-Import, Kompilieren, Dateien, Zotero, Add-ons) liegt
 * in Rust (`src-tauri`); hier werden nur Editor, Ansichten und Dialoge
 * koordiniert. Ablauf Visuell ↔ Code: siehe docs/ARCHITEKTUR.md (Datenfluss Dokument).
 */
import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { CSSProperties } from "react";
import { accentTextColor, parseHex } from "./accentText";
import { EditorContent, useEditor } from "@tiptap/react";
import { useTrackChanges } from "./workspace/useTrackChanges";
import { usePdfNotes } from "./workspace/usePdfNotes";
import { PdfNotesDialog } from "./components/PdfNotesDialog";
import type { Transaction } from "@tiptap/pm/state";
import type { CodeViewHandle } from "./components/CodeView";
import type { BlockLines } from "./editor/syncLines";
import "katex/dist/katex.min.css";
import "./App.css";
import { api, errorText } from "./api";
import type { BlockCursor, TexMessage, Analysis } from "./api";
import { appExtensions } from "./editor/extensions";
import { FormatPainter } from "./editor/formatPainter";
import type { PageInfo } from "./editor/pagination";
import { invalidatePreviews, setPreviewPreambleProvider } from "./editor/latexPreview";
import { RUNTIME_META } from "./editor/nodeViews";
import { useCtrlWheel } from "./components/useCtrlWheel";
import { languageInfo, loadLanguage, translate } from "./i18n";
import type { UiLanguage } from "./i18n";
import { documentLanguage } from "./latex/languages";
import { open } from "@tauri-apps/plugin-dialog";
import { CiteSuggest } from "./components/CiteSuggest";
import { useSerialExport } from "./workspace/useSerialExport";
import { LiteratureDialog } from "./components/LiteratureDialog";
import { SpellCheck } from "./components/SpellCheck";
import { DataBar, DataLinksDialog } from "./components/DataLinks";
import { DataLinkDialog } from "./components/DataLinkDialog";
import { useDataLinks } from "./data/useDataLinks";
import { defaultDocumentSettings, getPageDimensions, normalizeSettings, withLanguageBibliography } from "./latex/settings";
import type { DocumentSettings } from "./latex/settings";
import { setRuntime } from "./state/runtime";
import type { AppPrefs, BackstageView, RecentFile } from "./components/Backstage";
import type { ChartInitial } from "./components/ChartDialog";
import type { CitationTab, CitationValue } from "./components/CitationDialog";
import { DialogProvider, useDialogs } from "./components/Dialogs";
import { PageCanvas } from "./components/PageCanvas";
import { PdfPreview } from "./components/PdfPreview";
import type { CompileStatus } from "./components/PdfPreview";
import { HoverTip } from "./components/HoverTip";
import { Ribbon } from "./components/Ribbon";
import type { ViewState } from "./components/Ribbon";
import { Ruler } from "./components/Ruler";
import { SearchPanel } from "./components/SearchPanel";
import type { Sketch } from "./sketch/SketchPad";
import { ReviewPanel } from "./components/ReviewPanel";
import { HistoryPanel } from "./components/HistoryPanel";
import { completionData } from "./monaco/completionData";
import { loadPrefs, loadRecent } from "./workspace/appPrefs";
import { MM, PAGE_GAP, fileName, loadRecovery, documentJson } from "./workspace/documentState";
import type { CodeBase, DocState, Notice, OfferedRecovery } from "./workspace/documentState";
import { createRibbonActions } from "./workspace/ribbonActions";
import { createShortcutRunner, useGlobalShortcuts } from "./workspace/shortcutRunner";
import { DialogHost } from "./workspace/DialogHost";
import { OutlinePane } from "./workspace/OutlinePane";
import { ExportProgress, NoticeList, StatusBar } from "./workspace/StatusBar";
import { TitleBar } from "./workspace/TitleBar";
import { useCompile } from "./workspace/useCompile";
import { useDocumentFiles } from "./workspace/useDocumentFiles";
import { useLatexMirror } from "./workspace/useLatexMirror";
import { useNodeEditing } from "./workspace/useNodeEditing";
import { useModeSwitch, usePendingReveal } from "./workspace/useModeSwitch";
import { useRecovery } from "./workspace/useRecovery";
import { useSlidesActions, useSlidesSession } from "./workspace/useSlidesSession";
import { useSystemSetup } from "./workspace/useSystemSetup";
import { useVersionHistory } from "./workspace/useVersionHistory";
import { useWindowSync } from "./workspace/useWindowSync";
import { useAddonHost } from "./addons/useAddonHost";
import { AddonDialog } from "./addons/AddonDialog";
import { AddonStatusItems } from "./addons/AddonStatusItems";
import { AddonCommandRuns, AddonCommandsContext, useAddonCommands } from "./addons/useAddonCommands";

const CodeView = lazy(() => import("./components/CodeView"));
const LatexMirrorPane = lazy(() => import("./components/LatexMirrorPane"));
// Selten gebraucht und groß: erst beim Öffnen laden (kleineres Haupt-Bundle, weniger Speicher beim Start)
const SketchPad = lazy(() => import("./sketch/SketchPad").then((module) => ({ default: module.SketchPad })));
const ChartDialog = lazy(() => import("./components/ChartDialog").then((module) => ({ default: module.ChartDialog })));
const CompareDialog = lazy(() => import("./components/CompareDialog").then((module) => ({ default: module.CompareDialog })));

// ---------------------------------------------------------------- Hauptkomponente

export default function App() {
  return (
    <DialogProvider>
      <Workspace />
    </DialogProvider>
  );
}

function Workspace() {
  const dialogs = useDialogs();
  const [prefs, setPrefs] = useState<AppPrefs>(loadPrefs);
  // Oberflächensprache erst umschalten, wenn ihre Übersetzungen geladen sind.
  const [uiLanguage, setUiLanguage] = useState<UiLanguage>(() => (prefs.language === "de" || prefs.language === "en" ? prefs.language : "en"));
  useEffect(() => {
    let cancelled = false;
    void loadLanguage(prefs.language).then(() => {
      if (!cancelled) setUiLanguage(prefs.language);
    });
    document.documentElement.lang = languageInfo(prefs.language).locale;
    return () => {
      cancelled = true;
    };
  }, [prefs.language]);
  const t = useCallback((text: string) => translate(uiLanguage, text), [uiLanguage]);
  const [systemDark, setSystemDark] = useState(() => window.matchMedia("(prefers-color-scheme: dark)").matches);
  const theme = prefs.theme === "system" ? (systemDark ? "dark" : "light") : prefs.theme;

  const [docState, setDocState] = useState<DocState | null>(null);
  const [settings, setSettingsState] = useState<DocumentSettings>(defaultDocumentSettings);
  const [customPreamble, setCustomPreamble] = useState<string | null>(null);
  const [mode, setModeState] = useState<"visual" | "code">("visual");
  const [code, setCode] = useState("");
  const [dirty, setDirty] = useState(false);
  const [view, setView] = useState<ViewState>(() => ({
    zoom: Number(localStorage.getItem("visutex-zoom")) || 100,
    paged: localStorage.getItem("visutex-paged") !== "false",
    showPdf: localStorage.getItem("visutex-show-pdf") === "true",
    showOutline: localStorage.getItem("visutex-show-outline") === "true",
    showRuler: localStorage.getItem("visutex-show-ruler") === "true",
    showMarks: localStorage.getItem("visutex-show-marks") === "true",
    compiling: false,
  }));
  const [backstage, setBackstage] = useState<BackstageView | null>("home");
  const [paletteOpen, setPaletteOpen] = useState(false);
  // Folien-Editor: Sitzung bleibt beim Schließen erhalten; ungespeicherte Änderungen lokal gesichert
  const { slidesOpen, setSlidesOpen, slidesSession, setSlidesSession, slidesKeyWritten } = useSlidesSession();
  const [recent, setRecent] = useState<RecentFile[]>(loadRecent);
  const [recovery, setRecovery] = useState<OfferedRecovery | null>(() => loadRecovery());
  // Teilen: Dialog und Kontextmenü der Titelleiste
  const [shareOpen, setShareOpen] = useState(false);
  /** Add-on-Dateien, deren Installation angeboten wird (Doppelklick, Datei → Öffnen) */
  const [addonQueue, setAddonQueue] = useState<string[]>([]);
  const [titleMenu, setTitleMenu] = useState<{ x: number; y: number } | null>(null);
  const [compileStatus, setCompileStatus] = useState<CompileStatus>({ state: "idle" });
  const [codeMessages, setCodeMessages] = useState<TexMessage[]>([]);
  const [revealLine, setRevealLine] = useState<{ line: number; column?: number; token: number } | null>(null);
  /** Cursor-Sync: Ziel im visuellen Editor, das nach dem Rendern des Moduswechsels gesetzt wird */
  const [pendingReveal, setPendingReveal] = useState<{ target: BlockCursor; token: number } | null>(null);
  const codeViewHandle = useRef<CodeViewHandle | null>(null);
  /** Cursorzeile der Code-Ansicht */
  const codeCursorLine = useRef(1);
  const [search, setSearch] = useState<{ replace: boolean } | null>(null);
  const [settingsDialog, setSettingsDialog] = useState<{ section?: string } | null>(null);
  const [literature, setLiterature] = useState(false);
  const [citationDialog, setCitationDialog] = useState<{ initial: CitationValue | null; pos: number | null; tab?: CitationTab } | null>(null);
  const [notices, setNotices] = useState<Notice[]>([]);
  const [pages, setPages] = useState<PageInfo[]>([{ chapter: "" }]);
  const [analysis, setAnalysis] = useState<Analysis | null>(null);
  /** Änderungszähler (Dokument, Einstellungen, Präambel): K1 vergleicht ihn mit dem Stand des letzten PDFs */
  const editRevision = useRef(0);
  const [formatPainterActive, setFormatPainterActive] = useState(false);
  const [paperHeight, setPaperHeight] = useState(0);
  /** Skizzier-Werkzeug: offen, Ausgangsmodell, ggf. Position des bearbeiteten TikZ-Blocks */
  const [sketch, setSketch] = useState<{ initial: Sketch | null; pos: number | null } | null>(null);
  const [chart, setChart] = useState<{ initial: ChartInitial | null; pos: number | null } | null>(null);
  /** Wird nach programmatischem Laden erhöht (setContent ohne update-Ereignis). */
  const [contentVersion, setContentVersion] = useState(0);

  // Abgleich Visuell ↔ Code
  /** Exakter LaTeX-Quelltext, der dem aktuellen visuellen Dokument entspricht (z. B. geöffnete .tex-Datei). */
  const docCode = useRef<string | null>(null);
  /** Stand beim Wechsel in die Code-Ansicht. */
  const codeBase = useRef<CodeBase | null>(null);
  /** Zuletzt kompiliert: PDF, Zeilen je Block (null: aus der Code-Ansicht bzw. ohne Zuordnung) */
  const lastCompiled = useRef<{ pdfId: number; blockLines: BlockLines | null } | null>(null);
  /** LaTeX des letzten Kompilierlaufs (automatisches Kompilieren überspringt unveränderte Stände). */
  const lastCompiledLatex = useRef("");
  const noticeId = useRef(0);
  const stateRef = useRef({ settings, customPreamble, mode, code, docState, dirty, prefs });
  stateRef.current = { settings, customPreamble, mode, code, docState, dirty, prefs };

  const notify = useCallback((message: string, kind: "info" | "error" = "info") => {
    const id = ++noticeId.current;
    setNotices((current) => [...current.slice(-3), { id, message, kind }]);
    window.setTimeout(() => setNotices((current) => current.filter((notice) => notice.id !== id)), kind === "error" ? 12000 : 6000);
  }, []);

  const markDirty = useCallback(() => setDirty(true), []);
  const insertImageRef = useRef<(files: File[]) => Promise<void>>(async () => undefined);

  // ---------------------------------------------------------------- Editor

  // Als Funktion: `useEditor` übernimmt seine Optionen bei jedem Rendern neu und überschriebe
  // später gesetzte Werte (Sprache, Rechtschreibung).
  const editorAttributes = useRef<Record<string, string>>({ class: "document-body", spellcheck: "true", lang: "de-DE", "aria-label": "Dokument" });
  const editor = useEditor({
    extensions: appExtensions(),
    content: { type: "doc", content: [{ type: "paragraph" }] },
    editorProps: {
      attributes: () => editorAttributes.current,
      handlePaste: (_view, event) => {
        const files = Array.from(event.clipboardData?.files ?? []).filter((file) => file.type.startsWith("image/"));
        if (files.length === 0) return false;
        void insertImageRef.current(files);
        return true;
      },
      handleDrop: (_view, event) => {
        const files = Array.from(event.dataTransfer?.files ?? []).filter((file) => file.type.startsWith("image/"));
        if (files.length === 0) return false;
        event.preventDefault();
        void insertImageRef.current(files);
        return true;
      },
    },
    onUpdate: ({ transaction }: { transaction: Transaction }) => {
      if (transaction.getMeta(RUNTIME_META)) return;
      docCode.current = null;
      markDirty();
    },
  });

  const painter = useMemo(() => (editor ? new FormatPainter(editor) : null), [editor]);
  useEffect(() => painter?.onChange(setFormatPainterActive), [painter]);

  // Laufzeitkontext für NodeViews
  useEffect(() => {
    setRuntime({ projectRoot: docState?.root ?? null, language: uiLanguage, allowOnline: prefs.allowOnline, settings, notify, customPreamble });
  }, [docState?.root, uiLanguage, prefs.allowOnline, settings, notify, customPreamble]);

  // Eigene Makros der Präambel (Anzeige von \REcv, \teil{a}, Formeln mit eigenen Befehlen)
  useEffect(() => {
    let cancelled = false;
    if (!customPreamble) {
      setRuntime({ macros: new Map() });
      return;
    }
    api
      .preambleMacros(customPreamble)
      .then((list) => {
        if (!cancelled) setRuntime({ macros: new Map(list.map((definition) => [definition.name, definition])) });
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [customPreamble]);

  // Vorschau für Roh-LaTeX: mit der Präambel, die auch beim Kompilieren gilt
  useEffect(() => {
    invalidatePreviews();
  }, [customPreamble, docState?.root]);
  useEffect(() => {
    setPreviewPreambleProvider(async () => {
      const current = stateRef.current;
      if (current.customPreamble) return current.customPreamble;
      const exported = await api.exportDocument(editor ? documentJson(editor) : { type: "doc" }, current.settings, null);
      return exported.preamble;
    });
  }, [editor]);

  // Rechtschreibung: eigene Prüfung, sobald ein System-Wörterbuch da ist, sonst die des WebView
  const [spellAvailable, setSpellAvailable] = useState(false);
  const [spellRevision, setSpellRevision] = useState(0);
  useEffect(() => {
    if (!editor) return;
    const lang = documentLanguage(settings.language).bcp47;
    const spellcheck = prefs.spellcheck && !spellAvailable ? "true" : "false";
    editorAttributes.current = { class: "document-body", spellcheck, lang, "aria-label": t("Dokument") };
    // leere Transaktion: ProseMirror liest die Attribute neu
    editor.view.dispatch(editor.state.tr.setMeta("addToHistory", false));
  }, [editor, settings.language, t, prefs.spellcheck, spellAvailable]);
  const addDictionary = useCallback(async () => {
    try {
      const path = await open({ multiple: false, filters: [{ name: t("Wörterbuch (Hunspell, .aff/.dic oder .oxt)"), extensions: ["aff", "dic", "oxt", "zip"] }] });
      if (typeof path !== "string") return;
      const name = await api.spellAddDictionary(path);
      setSpellRevision((value) => value + 1);
      notify(`${t("Wörterbuch hinzugefügt:")} ${name}`);
    } catch (error) {
      notify(errorText(error), "error");
    }
  }, [notify, t]);

  // Seitengeometrie für die Paginierung
  const dimensions = getPageDimensions(settings);
  const geometry = useMemo(
    () => ({
      enabled: view.paged && mode === "visual" && settings.columns === 1,
      pageHeight: dimensions.height * MM,
      marginTop: settings.margins.top * MM,
      marginBottom: settings.margins.bottom * MM,
      gap: PAGE_GAP,
      chapterNewPage: settings.documentClass === "scrreprt",
    }),
    [view.paged, mode, settings.columns, dimensions.height, settings.margins.top, settings.margins.bottom, settings.documentClass],
  );
  useEffect(() => {
    if (!editor) return;
    editor.commands.setPageGeometry(geometry);
  }, [editor, geometry]);
  useEffect(() => {
    if (!editor) return;
    const listener = (next: PageInfo[]) => setPages(next);
    editor.storage.pagination.listeners.add(listener);
    return () => {
      editor.storage.pagination.listeners.delete(listener);
    };
  }, [editor]);
  useEffect(() => {
    editor?.storage.pagination.remeasure();
  }, [editor, settings.defaultFontFamily, settings.defaultFontSize, settings.lineSpacing, settings.paragraphStyle, settings.margins.left, settings.margins.right, dimensions.width]);

  // K1: jede Änderung entwertet den Seitenzahl-Vergleich mit dem PDF
  useEffect(() => {
    editRevision.current += 1;
  }, [settings, customPreamble, contentVersion, docState?.root]);
  useEffect(() => {
    if (!editor) return;
    const bump = () => {
      editRevision.current += 1;
    };
    editor.on("update", bump);
    return () => {
      editor.off("update", bump);
    };
  }, [editor]);

  // Analyse (Labels, Gliederung, Wortzahl) in Rust, entprellt
  useEffect(() => {
    if (!editor) return;
    let timer: number | undefined;
    const run = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        void api
          .analyzeDocument(documentJson(editor))
          .then((result) => {
            setAnalysis(result);
            completionData.labels = result.labels.map((label) => label.label);
            completionData.citations = result.citationKeys;
          })
          .catch(() => undefined);
      }, 500);
    };
    run();
    editor.on("update", run);
    return () => {
      window.clearTimeout(timer);
      editor.off("update", run);
    };
  }, [editor, docState?.root, contentVersion]);

  // ---------------------------------------------------------------- Darstellung

  useEffect(() => {
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const listener = (event: MediaQueryListEvent) => setSystemDark(event.matches);
    media.addEventListener("change", listener);
    return () => media.removeEventListener("change", listener);
  }, []);
  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    const rootStyle = document.documentElement.style;
    rootStyle.setProperty("--accent", prefs.accent);
    const hex = /^#[0-9a-f]{6}$/i.test(prefs.accent) ? prefs.accent : "#2563eb";
    const [red, green, blue] = [1, 3, 5].map((offset) => parseInt(hex.slice(offset, offset + 2), 16));
    rootStyle.setProperty("--accent-soft", `rgba(${red}, ${green}, ${blue}, 0.14)`);
    rootStyle.setProperty("--accent-border", `rgba(${red}, ${green}, ${blue}, 0.35)`);
    // Text in Akzentfarbe: je nach Oberfläche aufgehellt/abgedunkelt (WCAG 4,5 : 1)
    const surface = parseHex(theme === "dark" ? "#2b2d31" : "#ffffff") ?? [255, 255, 255];
    rootStyle.setProperty("--accent-text", accentTextColor([red, green, blue], surface));
    rootStyle.setProperty("--accent-strong", `rgb(${Math.round(red * 0.85)}, ${Math.round(green * 0.85)}, ${Math.round(blue * 0.85)})`);
    localStorage.setItem("visutex-prefs", JSON.stringify(prefs));
  }, [theme, prefs]);
  useEffect(() => {
    localStorage.setItem("visutex-zoom", String(view.zoom));
    localStorage.setItem("visutex-paged", String(view.paged));
    localStorage.setItem("visutex-show-pdf", String(view.showPdf));
    localStorage.setItem("visutex-show-outline", String(view.showOutline));
    localStorage.setItem("visutex-show-ruler", String(view.showRuler));
    localStorage.setItem("visutex-show-marks", String(view.showMarks));
  }, [view.zoom, view.paged, view.showPdf, view.showOutline, view.showRuler, view.showMarks]);
  // Formatierungszeichen (¶) im Editor ein-/ausblenden
  useEffect(() => {
    editor?.commands.setFormattingMarks(view.showMarks);
  }, [editor, view.showMarks]);

  const {
    appInfo,
    setupStatus,
    setupView,
    setSetupView,
    updateInfo,
    setUpdateInfo,
    addons,
    reloadAddons,
    systemCheck,
    systemCheckOpen,
    setSystemCheckOpen,
    systemCheckBusy,
    runSystemCheck,
    refreshSetup,
    checkForUpdates,
    choosePackageDir,
    chooseVersionDir,
    chooseBackupDir,
    chooseBundle,
    enableOnline,
  } = useSystemSetup({ prefs, setPrefs, stateRef, notify, t });

  const { setReportTick, settledPending, listWindows, openNewWindow, cycleWindow } = useWindowSync({ docState, dirty, slidesOpen, slidesSession, setPrefs, setRecent, notify });

  // ---------------------------------------------------------------- Einstellungen

  const setSettings = useCallback(
    (next: DocumentSettings) => {
      setSettingsState(normalizeSettings(withLanguageBibliography(stateRef.current.settings, next)));
      docCode.current = null;
      markDirty();
    },
    [markDirty],
  );
  const updateSettings = useCallback(
    (patch: Partial<DocumentSettings>) => setSettings({ ...stateRef.current.settings, ...patch }),
    [setSettings],
  );

  // Änderungen nachverfolgen (R2.1)
  const trackChanges = useTrackChanges({
    editor,
    settings,
    updateSettings,
    reviewerName: prefs.reviewerName ?? "",
    reviewerInitials: prefs.reviewerInitials ?? "",
    notify,
    t,
  });

  // ---------------------------------------------------------------- Projekte

  const rememberRecent = useCallback((path: string) => {
    setRecent((current) => {
      const next = [{ path, name: fileName(path), openedAt: Date.now() }, ...current.filter((entry) => entry.path !== path)].slice(0, 12);
      localStorage.setItem("visutex-recent", JSON.stringify(next));
      return next;
    });
  }, []);

  // ---------------------------------------------------------------- Präsentationen (Folien-Editor)

  const { showSlides, slidesRef, slideActions, newPresentation, openPresentation, openBeamerFile } = useSlidesActions({ dialogs, t, slidesSession, setSlidesSession, setSlidesOpen, setBackstage, rememberRecent });

  // Versionsverlauf (useVersionHistory weiter unten): schon beim Speichern gebraucht
  const historyVisible = useRef(false);
  const loadHistoryRef = useRef<() => Promise<void>>(async () => undefined);
  const recordVersionRef = useRef<(path: string, root: string, latex: string | null) => Promise<void>>(async () => undefined);

  const { applyOpened, confirmDiscard, routeHere, newDocument, openDocument, restoreFromKeyRef, currentLatex, currentStored, syncFromCode, saveAs, saveToRef, saveRef, exportTex, exportZip, exportDocx, exportAsWeb, docxProgress, cancelDocx } = useDocumentFiles({
    editor,
    dialogs,
    t,
    notify,
    stateRef,
    docState,
    docCode,
    codeBase,
    lastCompiled,
    lastCompiledLatex,
    historyVisible,
    loadHistoryRef,
    recordVersionRef,
    settledPending,
    setReportTick,
    setupStatus,
    setupView,
    rememberRecent,
    openPresentation,
    openBeamerFile,
    setAddonQueue,
    setRecovery,
    setSlidesOpen,
    setBackstage,
    setSettingsState,
    setCustomPreamble,
    setContentVersion,
    setDocState,
    setDirty,
    setCompileStatus,
    setCodeMessages,
    setCode,
    setModeState,
  });
  const serial = useSerialExport({ editor, stateRef, syncFromCode, dialogs, notify, t, onStart: () => setBackstage(null) });

  // ---------------------------------------------------------------- Ansicht wechseln

  const { setMode } = useModeSwitch({ editor, dialogs, t, painter, stateRef, docCode, codeBase, codeViewHandle, syncFromCode, setCode, setSearch, setRevealLine, setModeState, setPendingReveal });

  // ---------------------------------------------------------------- Kompilieren

  const { lastMessages, compileBusy, compiledPdf, review, setReview, pdfReveal, offerPackageDownload, compile, compileRef, revealBlock, jumpFromPdf, jumpToMessage, runReview, showInPdf, exportPdf, savePdf } = useCompile({
    editor,
    dialogs,
    t,
    notify,
    stateRef,
    prefs,
    view,
    setView,
    mode,
    code,
    systemCheck,
    choosePackageDir,
    enableOnline,
    currentLatex,
    syncFromCode,
    setMode,
    editRevision,
    lastCompiled,
    lastCompiledLatex,
    codeCursorLine,
    setCompileStatus,
    setCodeMessages,
    setBackstage,
  });

  // PDF-Notizen übernehmen (R2.3)
  const { pdfNotes, openPdfNotes, applyPdfNotes, closePdfNotes } = usePdfNotes({
    editor,
    lastCompiled,
    lastCompiledLatex,
    currentLatex,
    compile,
    notify,
    t,
    locale: languageInfo(prefs.language).locale,
  });

  // Add-ons mit Code: Fenster-Seite der Host-API (Plan R1, A.4.2b)
  const addonHost = useAddonHost({
    editor,
    stateRef,
    docCode,
    codeViewHandle,
    slidesOpen,
    saveRef,
    markDirty,
    notify,
    dialogs,
    t,
    mode,
    contentVersion,
    code,
    compileRef,
    compiling: view.compiling,
    compileBusy,
    lastMessages,
    locale: prefs.language,
    theme,
    projectRoot: docState && !docState.temporary && docState.path ? docState.root : null,
  });
  const addonBump = addonHost.bump;
  // Befehle der Add-ons: Menüband, Befehlspalette, Tastenkürzel, Fortschrittszeile (AD-8)
  const addonCommands = useAddonCommands({ addons, mode, notify, t });

  /** Code-Ansicht: Änderung übernehmen (geändert gegenüber dem Stand beim Wechsel → ungespeichert). */
  const onCodeChange = useCallback(
    (value: string) => {
      addonBump();
      setCode(value);
      // sofort, nicht erst beim nächsten Rendern: Strg+S direkt nach dem Tippen speichert sonst den alten Text
      stateRef.current.code = value;
      if (value !== codeBase.current?.code) markDirty();
    },
    [markDirty, addonBump],
  );

  // ---------------------------------------------------------------- Versionsverlauf und Vergleich

  const {
    history,
    setHistory,
    comparison,
    setComparison,
    loadHistory,
    saveVersion,
    compareVersion,
    compareWithFile,
    restoreVersion,
    renameVersion,
    deleteVersion,
  } = useVersionHistory({ editor, dialogs, t, notify, stateRef, docCode, codeBase, saveToRef, currentLatex: currentStored, onCodeChange, markDirty, setContentVersion, setSettingsState, setCustomPreamble, historyVisible, loadHistoryRef, recordVersionRef });

  // ---------------------------------------------------------------- LaTeX-Spiegel (F41, geteilte Ansicht)

  const { showMirror, chooseSidePane, mirror, mirrorBusy } = useLatexMirror({ editor, showPdf: view.showPdf, mode, settings, customPreamble, contentVersion, stateRef, docCode });

  // Cursor-Sync Code → visuell (K2): Auswahl nach dem Rendern und der Paginierung setzen
  usePendingReveal({ editor, mode, pendingReveal, setPendingReveal });

  // ---------------------------------------------------------------- Wiederherstellung, externe Änderungen, Schließen

  const { prepareQuit, restoreRecovery, discardRecovery } = useRecovery({
    editor,
    dialogs,
    t,
    notify,
    stateRef,
    docCode,
    prefs,
    dirty,
    docState,
    code,
    settings,
    customPreamble,
    recovery,
    setRecovery,
    setDirty,
    setDocState,
    setBackstage,
    currentLatex: currentStored,
    codeBase,
    applyOpened,
    confirmDiscard,
    routeHere,
    restoreFromKeyRef,
    slidesRef,
    slidesKeyWritten,
    slideActions,
    setSlidesSession,
    setSlidesOpen,
    setupStatus,
    setupView,
  });

  useEffect(() => {
    if (!view.focus) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !document.querySelector(".modal-backdrop, .cite-suggest")) setView((value) => ({ ...value, focus: false }));
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [view.focus]);

  // ---------------------------------------------------------------- Verknüpfte Daten (CSV/Excel)

  const dataLinks = useDataLinks({
    editor,
    root: docState?.root ?? null,
    language: settings.language,
    documentPath: docState && !docState.temporary ? docState.path : null,
    autoUpdate: prefs.autoUpdateData,
    dialogs,
    notify,
    t,
  });

  // ---------------------------------------------------------------- Einfügen und Bearbeiten

  const {
    projectRoot,
    chooseImage,
    footnoteForm,
    acronymForm,
    glossaryForm,
    crossReferenceForm,
    sectionBreakForm,
    quantityForm,
    verticalSpaceForm,
    insertEnvironment,
    ensureBibFile,
    chooseBibliography,
    insertCitationValue,
    insertChart,
    commandDialog,
    documentCommands,
    insertDocumentCommand,
  } = useNodeEditing({
    editDataValue: (pos) => dataLinks.editValueAt(pos),
    editor,
    dialogs,
    t,
    notify,
    docState,
    analysis,
    customPreamble,
    settings,
    stateRef,
    updateSettings,
    insertImageRef,
    setCitationDialog,
    setSketch,
    setChart,
  });

  const actions = createRibbonActions({
    editor,
    mode,
    settings,
    dialogs,
    t,
    notify,
    painter,
    setMode,
    setBackstage,
    setSearch,
    setView,
    setSketch,
    setChart,
    dataLinks,
    openLiterature: () => (settings.bibliography.file ? setLiterature(true) : void chooseBibliography()),
    setCitationDialog,
    setSettingsDialog,
    updateSettings,
    chooseImage,
    ensureBibFile,
    chooseBibliography,
    compile,
    showInPdf,
    runReview,
    loadHistory,
    saveVersion,
    compareWithFile,
    showSlides,
    listWindows,
    openNewWindow,
    footnoteForm,
    acronymForm,
    glossaryForm,
    crossReferenceForm,
    sectionBreakForm,
    quantityForm,
    verticalSpaceForm,
    insertEnvironment,
    insertDocumentCommand,
  });

  // Nur Entwicklung: Zugang für automatisierte Tests im echten Fenster (WebView2-Remote-Debugging).
  useEffect(() => {
    if (!import.meta.env.DEV) return;
    (window as unknown as { __visutex: unknown }).__visutex = {
      editor,
      state: () => stateRef.current,
      actions,
      setMode,
      setCode: onCodeChange,
      saveTo: saveToRef.current,
      compile: compileRef.current,
      exportTex,
      applyOpened,
      // Screenshots/E2E-Tests (scripts/screenshots.mjs): Dateien ohne Dialog öffnen
      openDocument,
      openPresentation,
      runShortcut,
    };
  });

  // Tastenkürzel (frei belegbar unter Datei → Tastenkürzel, siehe src/shortcuts.ts)
  const runShortcut = createShortcutRunner({
    editor,
    actions,
    stateRef,
    saveRef,
    setView,
    setBackstage,
    setShareOpen,
    setPaletteOpen,
    setSearch,
    setMode,
    openDocument,
    saveAs,
    exportTex,
    exportPdf,
    showInPdf,
    openNewWindow,
    cycleWindow,
    runAddonCommand: addonCommands.runByKey,
    toggleTrackChanges: trackChanges.toggle,
  });
  useGlobalShortcuts(prefs.shortcuts, editor, runShortcut, addonCommands.shortcutCommands);

  // ---------------------------------------------------------------- Layout

  const paperRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const element = paperRef.current;
    if (!element) return;
    const observer = new ResizeObserver(() => setPaperHeight(element.offsetHeight));
    observer.observe(element);
    return () => observer.disconnect();
  }, [mode, backstage]);

  const zoom = view.zoom / 100;
  // Strg + Mausrad (bzw. Touchpad-Zoom) im Dokument: in 10-%-Schritten wie im Menüband
  const scrollerRef = useRef<HTMLDivElement>(null);
  useCtrlWheel(scrollerRef, (direction) =>
    setView((value) => ({ ...value, zoom: Math.min(200, Math.max(50, value.zoom + direction * 10)) })),
  );
  const paged = geometry.enabled;
  const pageWidthPx = dimensions.width * MM;
  const pageCount = paged ? pages.length : 1;
  const paperStyle = {
    "--page-width": `${pageWidthPx}px`,
    "--page-height": `${geometry.pageHeight}px`,
    "--page-gap": `${PAGE_GAP}px`,
    "--margin-top": `${settings.margins.top * MM}px`,
    "--margin-right": `${(settings.margins.right + (settings.twoside ? 0 : 0)) * MM}px`,
    "--margin-bottom": `${settings.margins.bottom * MM}px`,
    "--margin-left": `${(settings.margins.left + settings.bindingOffset) * MM}px`,
    "--doc-font": settings.defaultFontFamily === "Latin Modern Roman" ? "\"Latin Modern Roman\", \"Latin Modern\", serif" : `"${settings.defaultFontFamily}", "Latin Modern Roman", serif`,
    "--doc-font-size": `${settings.defaultFontSize}pt`,
    "--doc-line-height": String(1.2 * (settings.lineSpacing === 1.5 ? 1.25 : settings.lineSpacing === 2 ? 1.667 : settings.lineSpacing)),
    "--paragraph-indent": settings.paragraphStyle === "indent" ? "1.5em" : "0",
    "--paragraph-skip": settings.paragraphStyle === "skip" ? "0.6em" : "0",
    "--page-bg": settings.pageDisplayColor || "#ffffff",
    minHeight: paged ? `${pageCount * geometry.pageHeight + (pageCount - 1) * PAGE_GAP}px` : undefined,
  } as CSSProperties;

  const pdfPagesForCurrent = compiledPdf && compiledPdf.revision === editRevision.current ? compiledPdf.pages : null;
  const previewMatchesPdf = paged && pdfPagesForCurrent !== null && pdfPagesForCurrent === pageCount;
  const previewFontMissing = Boolean(appInfo?.availableFonts?.length) && !(appInfo?.availableFonts ?? []).includes(settings.defaultFontFamily);
  const currentPage = useMemo(() => {
    if (!editor || !paged) return 1;
    try {
      const coords = editor.view.coordsAtPos(editor.state.selection.head);
      const root = editor.view.dom.getBoundingClientRect();
      const y = (coords.top - root.top) / zoom;
      return Math.min(pages.length, Math.max(1, Math.floor(y / (geometry.pageHeight + PAGE_GAP)) + 1));
    } catch {
      return 1;
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [editor, paged, pages.length, analysis, zoom, geometry.pageHeight]);

  const numberingClass = `numbering-depth-${settings.numberingDepth} class-${settings.documentClass}${settings.columns > 1 ? ` columns-${settings.columns}` : ""}`;

  return (
    <AddonCommandsContext.Provider value={addonCommands}>
    <div className={`app${theme === "dark" ? " theme-dark" : ""}${view.focus ? " focus-mode" : ""}`}>
      {view.focus && (
        <button type="button" className="focus-exit" onClick={() => setView((value) => ({ ...value, focus: false }))}>
          {t("Fokus-Modus beenden (Esc)")}
        </button>
      )}
      <TitleBar
        prefs={prefs}
        setPrefs={setPrefs}
        mode={mode}
        docState={docState}
        dirty={dirty}
        customPreamble={customPreamble}
        view={view}
        setView={setView}
        actions={actions}
        t={t}
        runShortcut={runShortcut}
        setMode={setMode}
        showSlides={showSlides}
        setBackstage={setBackstage}
        setTitleMenu={setTitleMenu}
      />

      <Ribbon
        spelling={{
          enabled: prefs.spellcheck,
          available: spellAvailable,
          toggle: () => setPrefs((current) => ({ ...current, spellcheck: !current.spellcheck })),
          addDictionary: () => void addDictionary(),
        }}
        hasDataLinks={dataLinks.items.length > 0}
        editor={editor}
        mode={mode}
        actions={actions}
        settings={settings}
        view={view}
        onViewChange={(patch) => setView((value) => ({ ...value, ...patch }))}
        addons={addons}
        availableFonts={appInfo?.availableFonts ?? ["Latin Modern Roman"]}
        formatPainterActive={formatPainterActive}
        documentCommands={documentCommands}
        trackChanges={trackChanges}
        openPdfNotes={() => void openPdfNotes()}
      />
      {pdfNotes && (
        <PdfNotesDialog
          fileName={pdfNotes.fileName}
          notes={pdfNotes.notes}
          truncated={pdfNotes.truncated}
          onApply={(chosen) => applyPdfNotes(chosen)}
          onClose={closePdfNotes}
        />
      )}

      <div className={`workspace${view.showPdf ? " with-pdf" : ""}${view.showOutline ? " with-outline" : ""}`}>
        {view.showOutline && (
          <OutlinePane analysis={analysis} editor={editor} mode={mode} t={t} />
        )}
        {history && (
          <HistoryPanel
            documentPath={docState?.path && !docState.temporary ? docState.path : null}
            location={
              docState?.kind === "visutex"
                ? prefs.versionsInProject
                  ? t("in der Projektdatei – reist beim Verschieben und Umbenennen mit")
                  : t("nur auf diesem Computer (nicht in der Projektdatei)")
                : history.location
            }
            versions={history.versions}
            busy={history.busy}
            onRefresh={() => void loadHistory()}
            onClose={() => setHistory(null)}
            onSaveVersion={() => void saveVersion()}
            onCompareFile={() => void compareWithFile()}
            onCompare={(version) => void compareVersion(version)}
            onRestore={(version) => void restoreVersion(version)}
            onRename={(version) => void renameVersion(version)}
            onDelete={(version) => void deleteVersion(version)}
          />
        )}
        {review && (
          <ReviewPanel
            findings={review.findings}
            busy={review.busy}
            onRefresh={() => void runReview()}
            onClose={() => setReview(null)}
            onJump={(block) => {
              if (stateRef.current.mode === "code") void setMode("visual").then(() => revealBlock(block));
              else revealBlock(block);
            }}
            changes={{
              entries: trackChanges.entries,
              authorName: trackChanges.authorName,
              onJump: (entry) => {
                if (stateRef.current.mode === "code") void setMode("visual").then(() => trackChanges.jump(entry));
                else trackChanges.jump(entry);
              },
              // In der Code-Ansicht wäre der verborgene Editor veraltet: erst zur visuellen Ansicht wechseln
              // (dort wird der Eintrag im neu geladenen Dokument wiedergefunden).
              onResolve: (entry, accept) => {
                if (stateRef.current.mode === "code") void setMode("visual").then(() => trackChanges.resolve([entry], accept));
                else trackChanges.resolve([entry], accept);
              },
            }}
          />
        )}

        <main className="editor-pane">
          {mode === "visual" && search && editor && <SearchPanel editor={editor} replace={search.replace} onClose={() => setSearch(null)} />}
          {sketch && (
            <Suspense fallback={null}>
            <SketchPad
              initial={sketch.initial}
              editing={sketch.pos !== null}
              allowOnline={prefs.allowOnline}
              onClose={() => setSketch(null)}
              onInsert={(code, environment) => {
                if (!editor) return;
                const pos = sketch.pos;
                const node = pos !== null ? editor.state.doc.nodeAt(pos) : null;
                if (pos !== null && node?.type.name === "tikzBlock") {
                  editor.view.dispatch(editor.state.tr.setNodeMarkup(pos, undefined, { ...node.attrs, code, environment, preview: "", previewCode: "" }));
                } else {
                  editor.chain().focus().insertContent({ type: "tikzBlock", attrs: { code, environment, options: "" } }).run();
                }
                setSketch(null);
                notify(t("Skizze eingefügt – Vorschau wird kompiliert."));
              }}
            />
            </Suspense>
          )}
          {comparison && (
            <Suspense fallback={null}>
            <CompareDialog
              oldLabel={comparison.oldLabel}
              newLabel={comparison.newLabel}
              diff={comparison.diff}
              onClose={() => setComparison(null)}
              onRestore={comparison.version ? () => comparison.version && void restoreVersion(comparison.version) : undefined}
            />
            </Suspense>
          )}
          {chart && (
            <Suspense fallback={null}>
            <ChartDialog
              initial={chart.initial}
              decimalComma={documentLanguage(settings.language).decimal === ","}
              allowOnline={prefs.allowOnline}
              projectRoot={docState?.root ?? null}
              language={settings.language}
              onDone={(result) => {
                const pos = chart.pos;
                setChart(null);
                if (result && editor) insertChart(result, pos);
              }}
            />
            </Suspense>
          )}
          {literature && docState && (
            <LiteratureDialog
              projectRoot={docState.root}
              bibFile={settings.bibliography.file}
              cited={analysis?.citationKeys ?? []}
              onInsert={(key) => {
                setLiterature(false);
                editor?.chain().focus().insertContent({ type: "citation", attrs: { keys: key, command: "cite" } }).run();
              }}
              onClose={() => setLiterature(false)}
            />
          )}
          {mode === "visual" && <DataBar data={dataLinks} />}
          {mode === "visual" && (
            <SpellCheck
              editor={editor}
              language={settings.language}
              projectRoot={docState?.root ?? null}
              enabled={prefs.spellcheck}
              revision={spellRevision}
              onAvailability={setSpellAvailable}
            />
          )}
          {mode === "visual" && (
            <CiteSuggest
              editor={editor}
              projectRoot={docState?.root ?? null}
              bibFile={settings.bibliography.file}
              labels={analysis?.labels ?? []}
              onOpenDialog={() => setCitationDialog({ initial: null, pos: null })}
            />
          )}
          <DataLinksDialog
            data={dataLinks}
            autoUpdate={prefs.autoUpdateData}
            onAutoUpdate={(autoUpdateData) => setPrefs((current) => ({ ...current, autoUpdateData }))}
            onJump={(pos) => editor?.chain().focus().setNodeSelection(pos).scrollIntoView().run()}
          />
          {dataLinks.dialog && docState && (
            <DataLinkDialog
              root={docState.root}
              language={settings.language}
              purpose={dataLinks.dialog.purpose}
              initial={dataLinks.dialog.item?.link ?? null}
              onDone={dataLinks.finishDialog}
            />
          )}
          <div className="document-scroller" ref={scrollerRef} style={{ display: mode === "visual" ? undefined : "none" }}>
            {view.showRuler && (
              <Ruler
                pageWidthMm={dimensions.width}
                marginLeftMm={settings.margins.left + settings.bindingOffset}
                marginRightMm={settings.margins.right}
                bindingOffsetMm={settings.bindingOffset}
                zoom={zoom}
                onChange={({ left, right }) => updateSettings({ margins: { ...settings.margins, left, right } })}
              />
            )}
            <div className="paper-outer" style={{ width: pageWidthPx * zoom, height: paperHeight ? paperHeight * zoom : undefined, ["--zoom" as string]: zoom }}>
              <div ref={paperRef} data-doc-lang={settings.language} className={`paper${paged ? " paged" : " continuous"} ${numberingClass}`} style={{ ...paperStyle, transform: zoom === 1 ? undefined : `scale(${zoom})` }}>
                {paged && (
                  <PageCanvas
                    pages={pages}
                    pageHeight={geometry.pageHeight}
                    gap={PAGE_GAP}
                    marginTop={settings.margins.top * MM}
                    marginBottom={settings.margins.bottom * MM}
                    marginLeft={(settings.margins.left + settings.bindingOffset) * MM}
                    marginRight={settings.margins.right * MM}
                    settings={settings}
                  />
                )}
                <EditorContent editor={editor} className={`editor-host changes-${trackChanges.filter}`} />
              </div>
            </div>
          </div>
          {mode === "code" && (
            <Suspense fallback={<div className="loading">{t("Code-Editor wird geladen …")}</div>}>
              <CodeView
                value={code}
                onChange={onCodeChange}
                theme={theme}
                messages={codeMessages}
                reveal={revealLine}
                handleRef={codeViewHandle}
                onCompile={() => actions.compile()}
                onSave={() => void saveRef.current()}
                onCursorLine={(line) => (codeCursorLine.current = line)}
              />
            </Suspense>
          )}
        </main>

        {view.showPdf && (
          <aside className="pdf-pane" aria-label={showMirror ? t("LaTeX-Spiegel") : t("PDF-Vorschau")}>
            <div className="side-pane-switch" role="tablist" aria-label={t("Seitenleiste")}>
              <button type="button" role="tab" aria-selected={!showMirror} className={!showMirror ? "active" : ""} onClick={() => chooseSidePane("pdf")}>
                PDF
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={showMirror}
                className={showMirror ? "active" : ""}
                disabled={mode !== "visual"}
                title={mode !== "visual" ? t("Die Code-Ansicht ist bereits geöffnet") : t("LaTeX-Code des Dokuments neben der visuellen Ansicht (nur Ansicht)")}
                onClick={() => chooseSidePane("code")}
              >
                LaTeX
              </button>
            </div>
            {showMirror ? (
              <Suspense fallback={<div className="code-loading">{t("Code-Editor wird geladen …")}</div>}>
                <LatexMirrorPane
                  value={mirror?.text ?? ""}
                  cursor={mirror?.cursor ?? null}
                  busy={mirrorBusy}
                  theme={theme}
                  onEditInCode={() => void setMode("code")}
                />
              </Suspense>
            ) : (
              <PdfPreview
                status={compileStatus}
                onCompile={() => actions.compile()}
                onSavePdf={() => void savePdf()}
                onMessageClick={(message) => void jumpToMessage(message)}
                onOfferPackages={(files) => void offerPackageDownload(files)}
                onPageDoubleClick={(page, x, y) => void jumpFromPdf(page, x, y)}
                onShowInPdf={() => void showInPdf()}
                reveal={pdfReveal}
              />
            )}
          </aside>
        )}
      </div>

      <StatusBar
        document={docState?.path && !docState.temporary ? docState.path : "unbenannt"}
        mode={mode}
        paged={paged}
        currentPage={currentPage}
        pageCount={pageCount}
        previewMatchesPdf={previewMatchesPdf}
        pdfPagesForCurrent={pdfPagesForCurrent}
        previewFontMissing={previewFontMissing}
        analysis={analysis}
        settings={settings}
        appInfo={appInfo}
        view={view}
        setView={setView}
        actions={actions}
        t={t}
        extra={<>{docxProgress && <ExportProgress progress={docxProgress} onCancel={cancelDocx} t={t} />}{serial.progress && <ExportProgress progress={serial.progress} onCancel={serial.cancel} t={t} label="Serienbriefe werden erstellt …" />}<AddonCommandRuns t={t} /><AddonStatusItems items={addonHost.statusItems} onClick={addonHost.clickStatusItem} t={t} /></>}
      />

      <NoticeList notices={notices} setNotices={setNotices} />

      {addonHost.dialog && (
        <AddonDialog
          key={addonHost.dialog.requestId}
          request={addonHost.dialog.request}
          onDone={(result) => addonHost.dialogDone(addonHost.dialog?.requestId ?? "", result)}
        />
      )}

      <DialogHost
        commandDialog={commandDialog}
        t={t}
        notify={notify}
        prefs={prefs}
        setPrefs={setPrefs}
        mode={mode}
        docState={docState}
        dirty={dirty}
        settings={settings}
        customPreamble={customPreamble}
        setSettings={setSettings}
        setCustomPreamble={setCustomPreamble}
        appInfo={appInfo}
        projectRoot={projectRoot}
        settingsDialog={settingsDialog}
        setSettingsDialog={setSettingsDialog}
        chooseBibliography={chooseBibliography}
        citationDialog={citationDialog}
        setCitationDialog={setCitationDialog}
        ensureBibFile={ensureBibFile}
        insertCitationValue={insertCitationValue}
        setupView={setupView}
        setSetupView={setSetupView}
        setupStatus={setupStatus}
        refreshSetup={refreshSetup}
        prepareQuit={prepareQuit}
        updateInfo={updateInfo}
        setUpdateInfo={setUpdateInfo}
        checkForUpdates={checkForUpdates}
        systemCheckOpen={systemCheckOpen}
        setSystemCheckOpen={setSystemCheckOpen}
        systemCheck={systemCheck}
        systemCheckBusy={systemCheckBusy}
        runSystemCheck={runSystemCheck}
        chooseBundle={chooseBundle}
        choosePackageDir={choosePackageDir}
        chooseVersionDir={chooseVersionDir}
        chooseBackupDir={chooseBackupDir}
        enableOnline={enableOnline}
        titleMenu={titleMenu}
        setTitleMenu={setTitleMenu}
        shareOpen={shareOpen}
        setShareOpen={setShareOpen}
        saveRef={saveRef}
        addonQueue={addonQueue}
        setAddonQueue={setAddonQueue}
        reloadAddons={reloadAddons}
        slidesOpen={slidesOpen}
        setSlidesOpen={setSlidesOpen}
        slidesSession={slidesSession}
        setSlidesSession={setSlidesSession}
        slidesRef={slidesRef}
        slideActions={slideActions}
        rememberRecent={rememberRecent}
        openDocument={openDocument}
        paletteOpen={paletteOpen}
        setPaletteOpen={setPaletteOpen}
        runShortcut={runShortcut}
        backstage={backstage}
        setBackstage={setBackstage}
        recent={recent}
        recovery={recovery}
        newDocument={newDocument}
        newPresentation={newPresentation}
        showSlides={showSlides}
        restoreRecovery={restoreRecovery}
        discardRecovery={discardRecovery}
        saveAs={saveAs}
        exportTex={exportTex}
        exportZip={exportZip}
        exportDocx={exportDocx}
        exportAsWeb={exportAsWeb}
        exportSerial={serial.start}
        exportPdf={exportPdf}
      />
      <HoverTip shortcuts={prefs.shortcuts} language={prefs.language} codeView={mode === "code"} />
    </div>
    </AddonCommandsContext.Provider>
  );
}

