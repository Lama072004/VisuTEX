// Dokument öffnen, anlegen, speichern und exportieren: `applyOpened`, Rückfrage bei ungespeicherten Änderungen,
// Fenster-Regel beim Öffnen (F41), bereitliegende Dateien beim Start, `currentLatex` (exakter Quelltext bzw. Export),
// `syncFromCode` (Code → Dokument), Speichern (.visutex/.tex mit Version) und Export (.tex/.zip/.docx);
// Word-Dokumente (.docx) öffnen als neues, ungespeichertes Dokument.
// Aus App.tsx ausgelagert (zusammenhängender Block, gleiche Effekt-Reihenfolge).
import { exportWeb } from "./exportWeb";
import type { WebFormat } from "./exportWeb";
import { useCallback, useEffect, useRef, useState } from "react";
import type { Dispatch, SetStateAction } from "react";
import type { Editor } from "@tiptap/core";
import { historyReset } from "../editor/historyReset";
import { open, save } from "@tauri-apps/plugin-dialog";
import { api, errorText, isTauri } from "../api";
import { addonEvents } from "../addons/addonEvents";
import type { EmbeddedAsset, NewDocumentRequest, OpenedProject, Project, SavedFile, SetupStatus, TemplateInfo, TexMessage, WindowDoc } from "../api";
import type { BackstageView } from "../components/Backstage";
import type { DialogApi } from "../components/Dialogs";
import type { CompileStatus } from "../components/PdfPreview";
import type { BlockLines } from "../editor/syncLines";
import { languageInfo } from "../i18n";
import { normalizeSettings } from "../latex/settings";
import type { DocumentSettings } from "../latex/settings";
import { samePath } from "../windowSession";
import { fileName, documentJson } from "./documentState";
import { isPartialDocument, lacksDocument, wrapPartial } from "./partialFile";
import type { CodeBase, DocState, OfferedRecovery, StateSnapshot } from "./documentState";
import { IS_MAIN_WINDOW, RECOVERY_KEY, WINDOW_LABEL } from "./windowContext";

export type DocumentFilesContext = {
  editor: Editor | null;
  dialogs: DialogApi;
  t: (text: string) => string;
  notify: (message: string, kind?: "info" | "error") => void;
  stateRef: { current: StateSnapshot };
  docState: DocState | null;
  docCode: { current: string | null };
  codeBase: { current: CodeBase | null };
  lastCompiled: { current: { pdfId: number; blockLines: BlockLines | null } | null };
  lastCompiledLatex: { current: string };
  historyVisible: { current: boolean };
  loadHistoryRef: { current: () => Promise<void> };
  recordVersionRef: { current: (path: string, root: string, latex: string | null) => Promise<void> };
  settledPending: { current: boolean };
  setReportTick: Dispatch<SetStateAction<number>>;
  setupStatus: SetupStatus | null;
  setupView: "setup" | "uninstall" | null;
  rememberRecent: (path: string) => void;
  openPresentation: (path: string) => Promise<void>;
  /** Beamer-Dokument als Präsentation öffnen (false: wie gewöhnliches Dokument weiter) */
  openBeamerFile: (path: string) => Promise<boolean>;
  setAddonQueue: Dispatch<SetStateAction<string[]>>;
  setRecovery: Dispatch<SetStateAction<OfferedRecovery | null>>;
  setSlidesOpen: Dispatch<SetStateAction<boolean>>;
  setBackstage: Dispatch<SetStateAction<BackstageView | null>>;
  setSettingsState: Dispatch<SetStateAction<DocumentSettings>>;
  setCustomPreamble: Dispatch<SetStateAction<string | null>>;
  setContentVersion: Dispatch<SetStateAction<number>>;
  setDocState: Dispatch<SetStateAction<DocState | null>>;
  setDirty: Dispatch<SetStateAction<boolean>>;
  setCompileStatus: Dispatch<SetStateAction<CompileStatus>>;
  setCodeMessages: Dispatch<SetStateAction<TexMessage[]>>;
  setCode: Dispatch<SetStateAction<string>>;
  setModeState: Dispatch<SetStateAction<"visual" | "code">>;
};

/** Neues Dokument oben beginnen: die Arbeitsfläche behält sonst die Bildlaufposition des vorigen. */
function scrollToTop(dom: Element) {
  const reset = () => dom.closest(".document-scroller")?.scrollTo({ top: 0, left: 0 });
  reset();
  // noch einmal nach dem Rendern: `focus` rollt erst im nächsten Bild zur (alten) Schreibmarke
  requestAnimationFrame(() => requestAnimationFrame(reset));
}

export function useDocumentFiles(context: DocumentFilesContext) {
  const {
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
  } = context;
  const applyOpened = useCallback(
    (opened: OpenedProject, name?: string) => {
      if (!editor) return;
      const project = opened.project;
      setSlidesOpen(false);
      setSettingsState(normalizeSettings(project.settings));
      setCustomPreamble(project.customPreamble);
      editor.commands.setContent(project.document, { emitUpdate: false });
      // Neuer Rückgängig-Verlauf: Sonst leert Strg+Z das geöffnete Dokument oder holt das vorige zurück
      const reset = historyReset(editor.state);
      if (reset) editor.view.dispatch(reset);
      setContentVersion((value) => value + 1);
      editor.commands.focus("start");
      scrollToTop(editor.view.dom);
      docCode.current = project.code;
      codeBase.current = null;
      setDocState({
        root: opened.root,
        path: opened.path,
        kind: opened.kind,
        temporary: opened.temporary,
        stamp: opened.stamp,
        includedFiles: opened.includedFiles ?? [],
        name: name ?? (fileName(opened.path) || t("Unbenannt")),
        partial: opened.partial === true,
      });
      setDirty(false);
      setCompileStatus({ state: "idle" });
      setCodeMessages([]);
      lastCompiled.current = null;
      lastCompiledLatex.current = "";
      if (project.lastMode === "code" && project.code) {
        setCode(project.code);
        setModeState("code");
      } else {
        setModeState("visual");
      }
      if (opened.partial) notify(t("Teildatei ohne Präambel: Zum Anzeigen und Setzen ergänzt VisuTeX eine Präambel, gespeichert wird nur der Inhalt."));
      for (const warning of opened.warnings.slice(0, 3)) notify(warning);
      if (opened.missingFiles.length) notify(`${t("Fehlende Dateien im Projektordner:")} ${opened.missingFiles.join(", ")}`, "error");
      if (opened.path) rememberRecent(opened.path);
      setBackstage(null);
      addonEvents.documentOpened(opened.temporary ? null : opened.path);
    },
    [editor, notify, rememberRecent, t],
  );

  /** Datei laden und anzeigen: Word-Dokumente werden zu einem neuen, ungespeicherten Dokument. */
  const loadAndApply = useCallback(
    async (path: string) => {
      if (!path.toLowerCase().endsWith(".docx")) {
        applyOpened(await api.loadProject(path));
        return;
      }
      const opened = await api.importDocx(path);
      const warnings = opened.warnings;
      applyOpened({ ...opened, warnings: [] }, fileName(path).replace(/\.docx$/i, ""));
      if (warnings.length) {
        await dialogs.alert(t("Word-Dokument übernommen"), `${t("Nicht alles ließ sich genau übernehmen:")}\n\n${warnings.join("\n")}`);
      }
    },
    [applyOpened, dialogs, t],
  );

  /** Fragt bei ungespeicherten Änderungen nach; false = abbrechen. */
  const confirmDiscard = useCallback(async () => {
    if (!stateRef.current.dirty) return true;
    const answer = await dialogs.confirm({
      title: t("Ungespeicherte Änderungen"),
      message: t("Das Dokument enthält ungespeicherte Änderungen. Jetzt speichern?"),
      confirmLabel: t("Speichern"),
      thirdLabel: t("Nicht speichern"),
    });
    if (answer === "third") return true;
    if (answer === true) return saveRef.current();
    return false;
  }, [dialogs, t]);

  /**
   * Neues Dokument hier anlegen (ohne Rückfrage – nur in einem leeren Fenster bzw. auf Wunsch
   * eines anderen Fensters, das ein neues Fenster dafür geöffnet hat).
   */
  const createDocumentHere = useCallback(
    async (request: NewDocumentRequest) => {
      try {
        const opened = await api.newProject(request.template, request.addon, languageInfo(stateRef.current.prefs.language).documentLanguage);
        applyOpened(opened, t("Unbenannt"));
        setDirty(false);
        localStorage.removeItem(RECOVERY_KEY);
        setRecovery((current) => (current?.key === RECOVERY_KEY ? null : current));
      } catch (error) {
        await dialogs.alert(t("Neues Dokument"), errorText(error));
      }
    },
    [applyOpened, dialogs, t],
  );

  /**
   * Fenster-Regel (F41, wie Word): Ein leeres Fenster wird benutzt, sonst öffnet ein neues Fenster –
   * ist die Datei schon offen, kommt ihr Fenster nach vorn. `true` = dieses Fenster übernimmt.
   */
  const routeHere = useCallback(async (paths: string[], request: NewDocumentRequest | null = null) => {
    if (!isTauri) return true;
    try {
      return (await api.openDocuments(paths, request)) === "here";
    } catch (error) {
      notify(errorText(error), "error");
      return false;
    }
  }, [notify]);

  const newDocument = useCallback(
    async (template: TemplateInfo | null) => {
      const addon = template?.source.startsWith("addon:") ? template.source.slice(6) : null;
      const request: NewDocumentRequest = { template: template?.id ?? null, addon, recovery: null };
      if (!(await routeHere([], request))) {
        setBackstage(null);
        return;
      }
      // dieses Fenster ist leer (bzw. ohne Fenster-Verwaltung im Browser): wie bisher
      if (!(await confirmDiscard())) return;
      await createDocumentHere(request);
    },
    [confirmDiscard, createDocumentHere, routeHere],
  );

  const openDocument = useCallback(
    async (path?: string) => {
      const selected =
        path ??
        (await open({
          title: t("Dokument öffnen"),
          multiple: false,
          filters: [
            { name: t("VisuTeX, LaTeX, Word und Präsentationen"), extensions: ["visutex", "json", "tex", "docx", "vtxslides", "vtxaddon"] },
            { name: t("VisuTeX-Projekt"), extensions: ["visutex", "json"] },
            { name: "LaTeX", extensions: ["tex"] },
            { name: t("Word-Dokument (.docx)"), extensions: ["docx"] },
            { name: t("VisuTeX-Präsentation"), extensions: ["vtxslides"] },
            { name: t("VisuTeX-Add-on"), extensions: ["vtxaddon"] },
          ],
        }));
      if (!selected || Array.isArray(selected)) return;
      // Add-on-Dateien werden nicht geöffnet, sondern zur Installation angeboten (wie bei Office)
      if (selected.toLowerCase().endsWith(".vtxaddon")) {
        setAddonQueue((queue) => [...queue, selected]);
        return;
      }
      // Leeres Fenster oder Datei schon hier offen: hier öffnen; sonst neues bzw. anderes Fenster
      if (!(await routeHere([selected]))) {
        setBackstage(null);
        return;
      }
      // Präsentationen öffnen im Folien-Editor; das Dokument bleibt geöffnet.
      if (selected.toLowerCase().endsWith(".vtxslides")) {
        await openPresentation(selected);
        return;
      }
      // Beamer-Dokumente öffnen auf Wunsch im Folien-Editor
      if (selected.toLowerCase().endsWith(".tex") && (await openBeamerFile(selected))) return;
      if (!(await confirmDiscard())) return;
      try {
        await loadAndApply(selected);
      } catch (error) {
        await dialogs.alert(t("Öffnen fehlgeschlagen"), errorText(error));
      }
    },
    [confirmDiscard, dialogs, loadAndApply, openBeamerFile, openPresentation, routeHere, t],
  );

  /** Bereitliegende Dateien dieses Fensters öffnen (Start, Doppelklick bei laufender App) – ohne erneutes Verteilen. */
  const openHere = useCallback(
    async (path: string) => {
      if (path.toLowerCase().endsWith(".vtxslides")) {
        await openPresentation(path);
        return;
      }
      if (path.toLowerCase().endsWith(".tex") && (await openBeamerFile(path))) return;
      if (!(await confirmDiscard())) return;
      try {
        await loadAndApply(path);
      } catch (error) {
        await dialogs.alert(t("Öffnen fehlgeschlagen"), errorText(error));
      }
    },
    [confirmDiscard, dialogs, loadAndApply, openBeamerFile, openPresentation, t],
  );

  // Bereitliegende Dateien dieses Fensters (F41): beim Start (Doppelklick), bei laufender App
  // (Ereignis `open-files`) und in neuen Fenstern aus „Neu“/„Öffnen“. Add-ons zur Installation
  // anbieten, ein Dokument öffnen bzw. anlegen. Im ersten Fenster erst nach Einrichtung/Deinstallation;
  // erst wenn das Startdokument steht (sonst ersetzte es das geöffnete).
  const [openFilesTick, setOpenFilesTick] = useState(0);
  useEffect(() => {
    if (!isTauri) return;
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    void api
      .onOpenFiles(() => setOpenFilesTick((value) => value + 1))
      .then((handler) => {
        if (cancelled) handler();
        else unlisten = handler;
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);
  const startupBusy = useRef(false);
  const startupAgain = useRef(false);
  const restoreFromKeyRef = useRef<(key: string) => Promise<void>>(async () => undefined);
  const documentReady = docState !== null;
  useEffect(() => {
    if (!isTauri || !setupStatus || !documentReady) return;
    if (IS_MAIN_WINDOW && (setupView || setupStatus.showSetup || setupStatus.uninstallRequested)) return;
    // Abholen ist einmalig (Rust) – ein erneuter Lauf findet nur Neues; nie zwei zugleich
    if (startupBusy.current) {
      startupAgain.current = true;
      return;
    }
    startupBusy.current = true;
    void api
      .startupFiles()
      .then(async (start) => {
        if (start.addons.length) setAddonQueue((queue) => [...queue, ...start.addons.filter((file) => !queue.includes(file))]);
        if (start.newDocument?.recovery) await restoreFromKeyRef.current(start.newDocument.recovery);
        else if (start.newDocument) await createDocumentHere(start.newDocument);
        // weitere Dokumente hat Rust schon auf andere Fenster verteilt
        if (start.documents[0]) await openHere(start.documents[0]);
      })
      .catch(() => undefined)
      .finally(() => {
        startupBusy.current = false;
        settledPending.current = true;
        setReportTick((value) => value + 1);
        if (startupAgain.current) {
          startupAgain.current = false;
          setOpenFilesTick((value) => value + 1);
        }
      });
  }, [createDocumentHere, documentReady, openFilesTick, openHere, setupStatus, setupView]);

  /**
   * Aktuelles LaTeX (Code-Ansicht: Code; sonst exakter Quelltext oder Export). `quiet`: Export-Hinweise nicht melden.
   * `fileText`: bei einer Teildatei ohne Präambel der bekannte Dateiinhalt (sonst `null` – beim Speichern aus `latex`
   * abgeleitet); `latex` ist immer ein vollständiges Dokument zum Setzen.
   */
  const currentLatex = useCallback(async (quiet = false): Promise<{ latex: string; assets: EmbeddedAsset[]; generatedPreamble: string; blockLines: BlockLines | null; fileText: string | null }> => {
    const current = stateRef.current;
    const partial = isPartialDocument(current);
    if (current.mode === "code") {
      const generatedPreamble = codeBase.current?.generatedPreamble ?? "";
      const base = { assets: codeBase.current?.assets ?? [], generatedPreamble, blockLines: null };
      // Teildatei: Code ohne \begin{document} ist der Inhalt selbst (z. B. wiederhergestellte Version)
      if (partial && lacksDocument(current.code)) return { ...base, latex: wrapPartial(current.code, generatedPreamble), fileText: current.code };
      const unchanged = partial && docCode.current !== null && codeBase.current?.code === current.code;
      return { ...base, latex: current.code, fileText: unchanged ? docCode.current : null };
    }
    // Teildatei: `docCode` ist der Dateiinhalt ohne Präambel – gesetzt wird der Export (vollständiges Dokument)
    const exported = await api.exportDocument(editor ? documentJson(editor) : { type: "doc" }, current.settings, current.customPreamble, partial ? null : docCode.current, partial);
    if (docCode.current !== null && !partial) {
      // Originalcode eines unveränderten Fremddokuments: Blockzeilen gelten im Originalcode (geortet oder zeichengleich)
      const blockLines = exported.blockLinesLocated || docCode.current === exported.latex ? exported.blockLines : null;
      return { latex: docCode.current, assets: exported.assets, generatedPreamble: exported.generatedPreamble, blockLines, fileText: null };
    }
    if (!quiet) for (const warning of exported.warnings.slice(0, 2)) notify(warning);
    return { latex: exported.latex, assets: exported.assets, generatedPreamble: exported.generatedPreamble, blockLines: exported.blockLines, fileText: partial ? docCode.current : null };
  }, [editor, notify]);

  /**
   * Wie `currentLatex`, aber mit dem Text, wie er in der Datei stünde: bei Teildateien nur der Inhalt. Für
   * Versionen, Sicherungen und Vergleiche – sonst käme beim Wiederherstellen eine Präambel in die Datei.
   */
  const currentStored = useCallback(
    async (quiet = false) => {
      const current = await currentLatex(quiet);
      if (!stateRef.current.docState?.partial) return current;
      const text = current.fileText ?? (await api.partialFileText(current.latex, current.generatedPreamble)).text;
      return { ...current, latex: text };
    },
    [currentLatex],
  );

  /** Übernimmt geänderten Code in das visuelle Dokument (ohne die Ansicht zu wechseln). */
  const syncFromCode = useCallback(async (locate = false) => {
    const current = stateRef.current;
    if (!editor || current.mode !== "code") return true;
    let base = codeBase.current;
    // Teildatei: `docCode` ist der Dateiinhalt ohne Präambel, nie der Code der Code-Ansicht
    const partial = isPartialDocument(current);
    try {
      if (!base) {
        // Projekt wurde direkt in der Code-Ansicht geöffnet: Vergleichsstand nachträglich bilden.
        if (!locate && !partial && docCode.current !== null && current.code === docCode.current) return true;
        const exported = await api.exportDocument(documentJson(editor), current.settings, current.customPreamble, partial ? null : docCode.current, partial);
        base = { code: (partial ? null : docCode.current) ?? exported.latex, generatedPreamble: exported.generatedPreamble, assets: exported.assets, blockLines: exported.blockLines };
        codeBase.current = base;
      }
      if (base.code === current.code) return true;
      const result = await api.codeToDocument({
        code: current.code,
        settings: current.settings,
        generatedPreamble: base.generatedPreamble,
        customPreamble: current.customPreamble,
        projectRoot: current.docState?.root ?? null,
        locateBlocks: locate,
      });
      editor.commands.setContent(result.document, { emitUpdate: false });
      setContentVersion((value) => value + 1);
      setSettingsState(normalizeSettings(result.settings));
      setCustomPreamble(result.customPreamble);
      // Teildatei (weiterhin ohne eigene Präambel): Inhalt beim Speichern aus dem Export
      const stillPartial = current.docState?.partial === true && result.customPreamble === null;
      docCode.current = stillPartial ? (lacksDocument(current.code) ? current.code : null) : current.code;
      codeBase.current = { ...base, code: current.code, blockLines: result.blockLines };
      if (result.rawBlockCount > 0) notify(`${result.rawBlockCount} ${t("Abschnitt(e) bleiben als LaTeX-Block erhalten (keine visuelle Entsprechung).")}`);
      if (result.missingResources.length) notify(`${t("Fehlende Dateien:")} ${result.missingResources.join(", ")}`, "error");
      return true;
    } catch (error) {
      await dialogs.alert(t("Code konnte nicht übernommen werden"), errorText(error));
      return false;
    }
  }, [dialogs, editor, notify, t]);

  const saveAs = useCallback(async (): Promise<boolean> => {
    const current = stateRef.current.docState;
    if (!editor || !current) return false;
    const suggested = current.path ?? `${t("Dokument")}.visutex`;
    const path = await save({
      title: t("Speichern unter"),
      defaultPath: suggested,
      filters: [
        { name: t("VisuTeX-Projekt"), extensions: ["visutex"] },
        { name: t("LaTeX-Dokument"), extensions: ["tex"] },
      ],
    });
    if (!path) return false;
    // Datei in einem anderen Fenster offen? Überschreiben dort verlöre beim nächsten Speichern Änderungen.
    if (isTauri) {
      const windowsLike = /^[a-z]:[\\/]|^\\\\/i.test(path);
      const windows = await api.windowsList().catch(() => [] as WindowDoc[]);
      const other = windows.find((entry) => entry.label !== WINDOW_LABEL && (samePath(entry.path, path, windowsLike) || samePath(entry.slidesPath, path, windowsLike)));
      if (other) {
        const answer = await dialogs.confirm({
          title: t("Speichern unter"),
          message: `${fileName(path)} ${t("ist in einem anderen Fenster geöffnet. Trotzdem überschreiben? Das andere Fenster zeigt danach einen veralteten Stand.")}`,
          confirmLabel: t("Überschreiben"),
          cancelLabel: t("Abbrechen"),
          danger: true,
        });
        if (answer !== true) return false;
      }
    }
    const kind = path.toLowerCase().endsWith(".tex") ? "tex" : "visutex";
    return saveToRef.current(path, kind, current.root);
  }, [dialogs, editor, t]);

  const saveTo = useCallback(
    async (path: string, kind: "visutex" | "tex", sourceRoot: string | null, versionName: string | null = null): Promise<boolean> => {
      if (!editor) return false;
      if (!(await syncFromCode())) return false;
      const current = stateRef.current;
      try {
        let saved: SavedFile;
        let savedLatex: string | null = null;
        // Teildatei ohne Präambel bleibt Teildatei (Review-Nachprüfung M-2); Rust prüft die Präambel selbst
        let partial = false;
        if (kind === "tex") {
          const { latex, assets, generatedPreamble, fileText } = await currentLatex();
          let text = latex;
          if (current.docState?.partial) {
            const result = fileText !== null ? { text: fileText, partial: true } : await api.partialFileText(latex, generatedPreamble);
            text = result.text;
            partial = result.partial;
            if (!partial) notify(t("Die Präambel wurde geändert: Die Datei wird jetzt als vollständiges Dokument gespeichert."));
          }
          saved = await api.exportTex(path, text, assets, sourceRoot);
          docCode.current = text;
          savedLatex = text;
        } else {
          const project: Project = {
            format: "visutex-project",
            version: 2,
            settings: current.settings,
            document: editor.getJSON(),
            customPreamble: current.customPreamble,
            lastMode: current.mode,
            // Inhalt einer Teildatei ist kein vollständiges Dokument – die Projektdatei braucht ihn nicht
            code: current.mode === "code" ? current.code : isPartialDocument(current) ? null : docCode.current,
          };
          // Projektdatei wie .docx: LaTeX, Bilder/Literatur und Verlauf in einer Datei (Version legt Rust an)
          const { latex } = await currentLatex(true);
          const previousPath = current.docState?.temporary ? null : (current.docState?.path ?? null);
          saved = await api.saveProject(path, project, sourceRoot, latex, { include: current.prefs.versionsInProject, name: versionName }, previousPath);
          if (saved.versionError) notify(`${t("Version konnte nicht angelegt werden:")} ${saved.versionError}`, "error");
          if (saved.version && historyVisible.current) window.setTimeout(() => void loadHistoryRef.current(), 0);
        }
        setDocState({ root: saved.root, path: saved.path, kind, temporary: false, stamp: saved.stamp, name: fileName(saved.path), includedFiles: kind === "tex" && current.docState?.root === saved.root ? (current.docState.includedFiles ?? []) : [], partial });
        setDirty(false);
        // Sicherungstimer (useRecovery) liest stateRef: nicht bis zum nächsten Render die gespeicherte Fassung neu sichern
        stateRef.current.dirty = false;
        rememberRecent(saved.path);
        localStorage.removeItem(RECOVERY_KEY);
        addonEvents.documentSaved(saved.path, kind);
        // Versionsverlauf: jedes Speichern legt eine Version an (unverändert: keine)
        if (kind === "tex") void recordVersionRef.current(saved.path, saved.root, savedLatex);
        if (saved.missingFiles.length) notify(`${t("Nicht gefundene Dateien (nicht kopiert):")} ${saved.missingFiles.join(", ")}`, "error");
        else if (saved.encodingChanged) notify(`${t("Gespeichert:")} ${fileName(saved.path)} – ${t("Datei wird als UTF-8 gespeichert")}`);
        else notify(`${t("Gespeichert:")} ${fileName(saved.path)}`);
        return true;
      } catch (error) {
        await dialogs.alert(t("Speichern fehlgeschlagen"), errorText(error));
        return false;
      }
    },
    [currentLatex, dialogs, editor, notify, rememberRecent, syncFromCode, t],
  );
  const saveToRef = useRef(saveTo);
  saveToRef.current = saveTo;

  const saveDocument = useCallback(async (): Promise<boolean> => {
    const current = stateRef.current.docState;
    if (!current) return false;
    if (!current.path || current.temporary) return saveAs();
    return saveTo(current.path, current.kind, current.root);
  }, [saveAs, saveTo]);
  const saveRef = useRef(saveDocument);
  saveRef.current = saveDocument;

  const exportTex = useCallback(async () => {
    const current = stateRef.current.docState;
    if (!current) return;
    const path = await save({ title: t("Als LaTeX exportieren"), defaultPath: `${(current.name || "dokument").replace(/\.[^.]+$/, "")}.tex`, filters: [{ name: "LaTeX", extensions: ["tex"] }] });
    if (!path) return;
    try {
      if (!(await syncFromCode())) return;
      const { latex, assets } = await currentLatex();
      const saved = await api.exportTex(path, latex, assets, current.root);
      notify(saved.missingFiles.length ? `${t("Exportiert, aber Dateien fehlen:")} ${saved.missingFiles.join(", ")}` : `${t("Exportiert:")} ${fileName(path)}`, saved.missingFiles.length ? "error" : "info");
      setBackstage(null);
    } catch (error) {
      await dialogs.alert(t("Export fehlgeschlagen"), errorText(error));
    }
  }, [currentLatex, dialogs, notify, syncFromCode, t]);

  /** LaTeX-Projekt als ZIP: .tex + Bilder/Literatur, ohne VisuTeX-Daten (Overleaf, TeXstudio …). */
  const exportZip = useCallback(async () => {
    const current = stateRef.current.docState;
    if (!current) return;
    const path = await save({ title: t("Als LaTeX-Projekt (ZIP) exportieren"), defaultPath: `${(current.name || "dokument").replace(/\.[^.]+$/, "")}.zip`, filters: [{ name: "ZIP", extensions: ["zip"] }] });
    if (!path) return;
    try {
      if (!(await syncFromCode())) return;
      const { latex, assets } = await currentLatex();
      const missing = await api.exportLatexZip(path, latex, assets, current.root);
      notify(missing.length ? `${t("Exportiert, aber Dateien fehlen:")} ${missing.join(", ")}` : `${t("Exportiert:")} ${fileName(path)}`, missing.length ? "error" : "info");
      setBackstage(null);
    } catch (error) {
      await dialogs.alert(t("Export fehlgeschlagen"), errorText(error));
    }
  }, [currentLatex, dialogs, notify, syncFromCode, t]);

  /** Stand eines laufenden Word-Exports (Statusleiste mit „Abbrechen“). */
  const [docxProgress, setDocxProgress] = useState<{ done: number; total: number } | null>(null);
  const docxAbort = useRef(false);
  const cancelDocx = useCallback(() => {
    docxAbort.current = true;
    void api.cancelDocxExport();
  }, []);

  /** Als Word-Dokument (.docx): Optionen abfragen, dann in Rust schreiben (LaTeX-Inhalte ohne Word-Entsprechung als Bild). */
  const exportAsWeb = useCallback(async (format: WebFormat) => {
    const current = stateRef.current.docState;
    if (!current || !editor) return;
    try {
      if (!(await syncFromCode())) return;
      const state = stateRef.current;
      const done = await exportWeb({
        format,
        document: documentJson(editor),
        settings: state.settings,
        customPreamble: state.customPreamble,
        projectRoot: current.root,
        name: (current.name || "dokument").replace(/\.[^.]+$/, ""),
      });
      if (!done) return;
      setBackstage(null);
      if (done.warnings.length) await dialogs.alert(t("Exportiert mit Hinweisen"), `${t("Exportiert:")} ${fileName(done.path)}\n\n${done.warnings.join("\n")}`);
      else notify(`${t("Exportiert:")} ${fileName(done.path)}`);
    } catch (error) {
      await dialogs.alert(t("Export fehlgeschlagen"), errorText(error));
    }
  }, [editor, dialogs, t, notify, syncFromCode, stateRef, setBackstage]);

  const exportDocx = useCallback(async () => {
    const current = stateRef.current.docState;
    if (!current || !editor) return;
    const choice = await dialogs.form({
      title: t("Als Word-Dokument exportieren"),
      description: t("Überschriften, Listen, Tabellen, Bilder, Formeln, Fußnoten und Querverweise werden als Word-Elemente übernommen; Zeichnungen und eigene LaTeX-Umgebungen als Bild."),
      fields: [
        { kind: "checkbox", name: "comments", label: t("Kommentare (%-Kommentarblöcke) als Word-Kommentare mitnehmen"), value: true },
        { kind: "checkbox", name: "changes", label: t("Nachverfolgte Änderungen als Word-Änderungen mitnehmen (sonst angenommen)"), value: true },
      ],
      submitLabel: t("Exportieren"),
    });
    if (!choice) return;
    const path = await save({ title: t("Als Word-Dokument exportieren"), defaultPath: `${(current.name || "dokument").replace(/\.[^.]+$/, "")}.docx`, filters: [{ name: t("Word-Dokument (.docx)"), extensions: ["docx"] }] });
    if (!path) return;
    try {
      if (!(await syncFromCode())) return;
      const state = stateRef.current;
      notify(t("Word-Dokument wird erstellt …"));
      // Stand beim Setzen der LaTeX-Inhalte als Bild
      docxAbort.current = false;
      setDocxProgress({ done: 0, total: 0 });
      const unlisten = await api.onDocxProgress(setDocxProgress).catch(() => null);
      const warnings = await api.exportDocx({
        path,
        document: documentJson(editor),
        settings: state.settings,
        customPreamble: state.customPreamble,
        projectRoot: current.root,
        options: { includeComments: Boolean(choice.comments), includeChanges: Boolean(choice.changes) },
        allowOnline: state.prefs.allowOnline,
      }).finally(() => {
        unlisten?.();
        setDocxProgress(null);
      });
      setBackstage(null);
      if (warnings.length) {
        await dialogs.alert(t("Exportiert mit Hinweisen"), `${t("Exportiert:")} ${fileName(path)}\n\n${warnings.join("\n")}`);
      } else {
        notify(`${t("Exportiert:")} ${fileName(path)}`);
      }
    } catch (error) {
      if (docxAbort.current) notify(t("Word-Export abgebrochen."));
      else await dialogs.alert(t("Export fehlgeschlagen"), errorText(error));
    }
  }, [dialogs, editor, notify, syncFromCode, t]);

  return { applyOpened, confirmDiscard, routeHere, newDocument, openDocument, restoreFromKeyRef, currentLatex, currentStored, syncFromCode, saveAs, saveToRef, saveRef, exportTex, exportZip, exportDocx, exportAsWeb, docxProgress, cancelDocx };
}
