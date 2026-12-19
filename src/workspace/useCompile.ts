// Kompilieren und PDF: Paket-Nachladen, Kompilieren (F5), automatisches Kompilieren, SyncTeX (PDF ↔ Dokument),
// „Zur Stelle“ einer Meldung (K4), Abgabe-Check, PDF speichern. Aus App.tsx ausgelagert; der Hook steht an der Stelle
// des bisherigen ersten Blocks, der zweite Block (ab „Im PDF zeigen“) folgte nach Callbacks ohne Effekte.
import { useCallback, useEffect, useRef, useState } from "react";
import type { Dispatch, SetStateAction } from "react";
import type { Editor } from "@tiptap/core";
import { NodeSelection, Selection } from "@tiptap/pm/state";
import { save } from "@tauri-apps/plugin-dialog";
import { api, errorText } from "../api";
import { addonEvents } from "../addons/addonEvents";
import type { CompileFailure, EmbeddedAsset, ReviewCompileInfo, ReviewFinding, SystemCheck, TexMessage } from "../api";
import type { AppPrefs, BackstageView } from "../components/Backstage";
import type { DialogApi } from "../components/Dialogs";
import type { CompileStatus, PdfReveal } from "../components/PdfPreview";
import type { ViewState } from "../components/Ribbon";
import { posFor } from "../editor/cursorSync";
import { flashBlock } from "../editor/syncFlash";
import { blockForLine, lineForBlock } from "../editor/syncLines";
import type { BlockLines } from "../editor/syncLines";
import { fileName, documentJson } from "./documentState";
import { createSingleFlight } from "./singleFlight";
import type { StateSnapshot } from "./documentState";

/** Entprellung des Live-PDFs (R3-7): so lange nach der letzten Änderung wird gesetzt */
export const LIVE_DEBOUNCE_MS = 600;

type PreparedLatex = { latex: string; assets: EmbeddedAsset[]; generatedPreamble: string; blockLines: BlockLines | null };

export type CompileContext = {
  editor: Editor | null;
  dialogs: DialogApi;
  t: (text: string) => string;
  notify: (message: string, kind?: "info" | "error") => void;
  stateRef: { current: StateSnapshot };
  prefs: AppPrefs;
  view: ViewState;
  setView: Dispatch<SetStateAction<ViewState>>;
  mode: "visual" | "code";
  code: string;
  systemCheck: SystemCheck | null;
  choosePackageDir: () => Promise<boolean>;
  enableOnline: () => Promise<void>;
  currentLatex: (quiet?: boolean) => Promise<{ latex: string; assets: EmbeddedAsset[]; generatedPreamble: string; blockLines: BlockLines | null }>;
  syncFromCode: (locate?: boolean) => Promise<boolean>;
  setMode: (next: "visual" | "code", options?: { syncCursor?: boolean; reveal?: { line: number; column?: number } }) => Promise<void>;
  editRevision: { current: number };
  lastCompiled: { current: { pdfId: number; blockLines: BlockLines | null } | null };
  lastCompiledLatex: { current: string };
  codeCursorLine: { current: number };
  setCompileStatus: Dispatch<SetStateAction<CompileStatus>>;
  setCodeMessages: Dispatch<SetStateAction<TexMessage[]>>;
  setBackstage: Dispatch<SetStateAction<BackstageView | null>>;
};

export function useCompile(context: CompileContext) {
  const { editor, dialogs, t, notify, stateRef, prefs, view, setView, mode, code, systemCheck, choosePackageDir, enableOnline, currentLatex, syncFromCode, setMode, editRevision, lastCompiled, lastCompiledLatex, codeCursorLine, setCompileStatus, setCodeMessages, setBackstage } = context;
  const setModeRef = useRef(setMode);
  setModeRef.current = setMode;
  /** „Im PDF zeigen“: Stelle, die die PDF-Vorschau anscrollt und kurz markiert */
  const [pdfReveal, setPdfReveal] = useState<PdfReveal | null>(null);
  /** Abgabe-Check: offen mit Funden (null = geschlossen) */
  const [review, setReview] = useState<{ findings: ReviewFinding[] | null; busy: boolean } | null>(null);
  const [compiledPdf, setCompiledPdf] = useState<{ pages: number; revision: number } | null>(null);
  /** Text und Blockzeilen des letzten Laufs (auch fehlgeschlagen): Grundlage für „Zur Stelle“ bei Meldungen */
  const messageSource = useRef<{ latex: string; blockLines: BlockLines | null } | null>(null);
  /** Letztes Kompilieren (auch fehlgeschlagen) für den Abgabe-Check */
  const lastCompileInfo = useRef<ReviewCompileInfo | null>(null);
  /** Meldungen des letzten Laufs (Add-on-Methode `compile.messages`) */
  const lastMessages = useRef<TexMessage[]>([]);

  /** Fehlen TeX-Dateien im mitgelieferten Bundle: Nachladen anbieten und nach dem Speicherort fragen. */
  const offerPackageDownload = useCallback(
    async (files: string[]) => {
      const location = stateRef.current.prefs.packageCacheDir || systemCheck?.packageCacheDir || t("Standard (App-Datenordner)");
      const answer = await dialogs.confirm({
        title: t("Fehlende TeX-Pakete"),
        message: `${t("Diese Dateien sind nicht im mitgelieferten TeX-Bundle enthalten:")}\n${files.slice(0, 12).join(", ")}\n\n${t("Sollen fehlende Pakete aus dem Internet nachgeladen werden? Sie werden dauerhaft gespeichert in:")}\n${location}`,
        confirmLabel: t("Nachladen"),
        cancelLabel: t("Nicht nachladen"),
        thirdLabel: t("Anderen Speicherort …"),
      });
      if (answer === "third") {
        if (await choosePackageDir()) void compileRef.current();
      } else if (answer === true) {
        await enableOnline();
        void compileRef.current();
      }
    },
    [choosePackageDir, dialogs, enableOnline, systemCheck?.packageCacheDir, t],
  );
  const offerPackageDownloadRef = useRef(offerPackageDownload);
  offerPackageDownloadRef.current = offerPackageDownload;

  /** Höchstens ein Kompilierlauf zugleich (Knopf, F5, Add-ons); Live-Läufe ersetzen einander (R3-7) */
  const flight = useRef(createSingleFlight<number | null>()).current;
  /** Laufnummer: nur der jüngste Lauf schreibt Ergebnis und Status */
  const runSeq = useRef(0);
  /** LaTeX des zuletzt gestarteten Laufs (unverändertes LaTeX wird nie erneut gesetzt) */
  const lastStartedLatex = useRef("");
  /** Letzter abgeschlossener Status (fertig/fehlgeschlagen): wird ein Lauf ohne Nachfolger abgebrochen, gilt er wieder */
  const settledStatus = useRef<CompileStatus>({ state: "idle" });
  const runCompile = useCallback(async (live = false, prepared?: PreparedLatex): Promise<number | null> => {
    const current = stateRef.current;
    if (!current.docState) return null;
    const seq = ++runSeq.current;
    const isLatest = () => seq === runSeq.current;
    setView((value) => ({ ...value, compiling: true }));
    setCompileStatus((previous) => {
      if (previous.state === "done" || previous.state === "failed") settledStatus.current = previous;
      return { state: "compiling", progress: t("Bereite vor …") };
    });
    const unlisten = await api.onCompileProgress((text) => {
      if (isLatest()) setCompileStatus({ state: "compiling", progress: text });
    }).catch(() => null);
    const startedAt = Date.now();
    let finished: { ok: boolean; messages: number } = { ok: false, messages: 0 };
    addonEvents.compileStarted();
    try {
      const revisionAtStart = editRevision.current;
      const { latex, assets, blockLines } = prepared ?? (await currentLatex(live));
      lastStartedLatex.current = latex;
      const root = current.docState.root;
      const allowOnline = current.prefs.allowOnline;
      // Live: Laufnummer mitgeben – ein zu spät eintreffender älterer Lauf bricht den neueren nicht ab
      const result = live
        ? await api.liveCompile(latex, root, assets, allowOnline, seq)
        : await api.compileDocument(latex, root, assets, allowOnline);
      // Ein neuerer Lauf läuft schon: dessen Ergebnis zählt
      if (!isLatest()) return null;
      messageSource.current = { latex, blockLines };
      lastCompiled.current = { pdfId: result.pdfId, blockLines };
      lastCompiledLatex.current = latex;
      setCompiledPdf({ pages: result.pages.length, revision: revisionAtStart });
      lastCompileInfo.current = {
        errors: result.messages.filter((message) => message.severity === "error").length,
        layoutIssues: result.layoutIssues ?? [],
        blockLines: blockLines ?? [],
      };
      setCompileStatus({ state: "done", result });
      setCodeMessages(result.messages);
      lastMessages.current = result.messages;
      finished = { ok: true, messages: result.messages.length };
      // PDF ohne fehlende Pakete erzeugt → Nachladen anbieten
      if (result.missingFiles?.length && !stateRef.current.prefs.allowOnline) {
        void offerPackageDownloadRef.current(result.missingFiles);
      }
      return result.pdfId;
    } catch (error) {
      const failure: CompileFailure =
        error && typeof error === "object" && "message" in error ? (error as CompileFailure) : { message: errorText(error), messages: [], log: "" };
      // Durch einen neueren Lauf ersetzt (Live-Setzen): still verwerfen
      if (!isLatest()) return null;
      if (failure.cancelled) {
        // Abgebrochen ohne Nachfolger (Fenster/F5): alten Stand zeigen, nächste Änderung setzt neu
        setCompileStatus(settledStatus.current);
        lastStartedLatex.current = "";
        return null;
      }
      setCompileStatus((previous) => ({
        state: "failed",
        failure,
        previous: previous.state === "done" ? previous.result : previous.state === "failed" ? previous.previous : null,
      }));
      setCodeMessages(failure.messages);
      lastMessages.current = failure.messages;
      finished = { ok: false, messages: failure.messages.length };
      lastCompileInfo.current = {
        errors: Math.max(1, failure.messages.filter((message) => message.severity === "error").length),
        layoutIssues: [],
        blockLines: [],
      };
      setView((value) => ({ ...value, showPdf: true }));
      if (failure.missingFiles?.length && !stateRef.current.prefs.allowOnline) {
        void offerPackageDownloadRef.current(failure.missingFiles);
      }
      return null;
    } finally {
      unlisten?.();
      if (isLatest()) setView((value) => ({ ...value, compiling: false }));
      addonEvents.compileFinished(finished.ok, finished.messages, Date.now() - startedAt);
    }
  }, [currentLatex, t]);
  const runCompileRef = useRef(runCompile);
  runCompileRef.current = runCompile;
  /** Während F5 läuft, angefallene Live-Läufe danach nachholen */
  const livePending = useRef(false);
  const compile = useCallback(
    (): Promise<number | null> =>
      flight.call(() => runCompileRef.current()).finally(() => {
        if (livePending.current) {
          livePending.current = false;
          void autoCompileRef.current();
        }
      }),
    [flight],
  );
  const compileBusy = useCallback(() => flight.isBusy(), [flight]);
  const compileRef = useRef(compile);
  compileRef.current = compile;

  /**
   * Live-Setzen (R3-7): unverändertes LaTeX nie; ein laufender Live-Lauf wird nicht abgewartet, sondern im
   * Setz-Dienst abgebrochen und durch den neuen ersetzt (kein Stau). Läuft gerade F5, folgt der Lauf danach.
   */
  const autoCompile = useCallback(async () => {
    if (flight.isBusy()) {
      livePending.current = true;
      return;
    }
    try {
      const prepared = await currentLatex(true);
      if (prepared.latex === lastCompiledLatex.current || prepared.latex === lastStartedLatex.current) return;
      // Während des Wartens kann F5 gestartet sein (Review N12): dann danach nachholen
      if (flight.isBusy()) {
        livePending.current = true;
        return;
      }
      // LaTeX nur einmal erzeugen (Review N11)
      await runCompileRef.current(true, prepared);
    } catch {
      // Fehler zeigt der Kompilierlauf selbst
    }
  }, [currentLatex, flight]);
  const autoCompileRef = useRef(autoCompile);
  autoCompileRef.current = autoCompile;

  /** Obersten Block im visuellen Editor auswählen, in die Mitte scrollen und kurz hervorheben. */
  const revealBlock = useCallback(
    (index: number) => {
      if (!editor || editor.state.doc.childCount === 0) return;
      const doc = editor.state.doc;
      const target = Math.max(0, Math.min(index, doc.childCount - 1));
      let pos = 0;
      for (let child = 0; child < target; child += 1) pos += doc.child(child).nodeSize;
      const node = doc.child(target);
      const selection = node.isAtom ? NodeSelection.create(doc, pos) : Selection.near(doc.resolve(pos + 1));
      editor.view.dispatch(editor.state.tr.setSelection(selection));
      editor.view.focus();
      const dom = editor.view.nodeDOM(pos);
      if (dom instanceof HTMLElement) dom.scrollIntoView({ block: "center", behavior: "smooth" });
      flashBlock(editor.view, pos, pos + node.nodeSize);
    },
    [editor],
  );

  /** Doppelklick ins PDF → Stelle im Dokument (visuell: Block, Code-Ansicht: Zeile). */
  const jumpFromPdf = useCallback(
    async (page: number, x: number, y: number) => {
      const compiled = lastCompiled.current;
      if (!compiled) return;
      const line = await api.synctexToSource(compiled.pdfId, page, x, y).catch(() => null);
      if (line === null) {
        notify(t("Für diese Stelle gibt es keine Zuordnung – bitte neu kompilieren."));
        return;
      }
      if (stateRef.current.mode === "visual" && compiled.blockLines) {
        revealBlock(blockForLine(compiled.blockLines, line));
        return;
      }
      await setModeRef.current("code", { syncCursor: false, reveal: { line } });
    },
    // setMode über setModeRef (aktuelle Fassung)
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [notify, revealBlock, t],
  );

  /**
   * „Zur Stelle“ einer Meldung (K4): Code-Ansicht → Zeile und Spalte; visuell → Block (über K2) mit Aufleuchten;
   * Präambel/ohne Blockzuordnung → Code-Ansicht. Verändert weder Dokument noch Code (nur Auswahl).
   */
  const jumpToMessage = useCallback(
    async (message: TexMessage) => {
      if (message.line === null || message.line === undefined) return;
      if (message.file) {
        notify(`${t("Die Stelle liegt in der Datei")} ${message.file}`);
        return;
      }
      const line = message.line;
      const column = message.column ?? 1;
      const source = messageSource.current;
      if (stateRef.current.mode === "visual" && editor && source?.blockLines?.length) {
        try {
          const target = await api.cursorToBlock(source.latex, source.blockLines, line, column);
          if (target?.inside) {
            const doc = editor.state.doc;
            const { pos, node } = posFor(doc, target);
            const safe = Math.min(pos, doc.content.size);
            const selection = node ? NodeSelection.create(doc, safe) : Selection.near(doc.resolve(safe));
            editor.view.dispatch(editor.state.tr.setSelection(selection).setMeta("addToHistory", false));
            editor.view.focus();
            const resolved = editor.state.doc.resolve(selection.from);
            const from = node ? safe : resolved.depth >= 1 ? resolved.before(1) : 0;
            const to = node ? safe + (doc.nodeAt(safe)?.nodeSize ?? 1) : resolved.depth >= 1 ? resolved.after(1) : doc.content.size;
            const dom = editor.view.nodeDOM(from);
            if (dom instanceof HTMLElement) dom.scrollIntoView({ block: "center", behavior: "smooth" });
            flashBlock(editor.view, from, to);
            return;
          }
        } catch {
          /* Rückfall: Code-Ansicht */
        }
      }
      await setModeRef.current("code", { syncCursor: false, reveal: { line, column } });
    },
    // setMode über setModeRef (aktuelle Fassung)
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [editor, notify, t],
  );

  /** Abgabe-Check ausführen (öffnet den Bereich bzw. aktualisiert ihn). */
  const runReview = useCallback(async () => {
    if (!editor) return;
    setReview((current) => ({ findings: current?.findings ?? null, busy: true }));
    try {
      if (stateRef.current.mode === "code") await syncFromCode();
      const current = stateRef.current;
      const findings = await api.reviewDocument(documentJson(editor), current.docState?.root ?? null, current.settings.bibliography.file, lastCompileInfo.current, current.settings.language);
      setReview({ findings, busy: false });
    } catch (error) {
      notify(errorText(error), "error");
      setReview((current) => current && { ...current, busy: false });
    }
    // syncFromCode ist weiter oben definiert und stabil
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [editor, notify]);

  /** Cursorstelle im PDF zeigen (visuell: aktueller Block, Code-Ansicht: Cursorzeile). */
  const showInPdf = useCallback(async () => {
    const compiled = lastCompiled.current;
    if (!compiled) {
      notify(t("Bitte zuerst kompilieren (F5) – danach lässt sich die Stelle im PDF zeigen."));
      return;
    }
    const current = stateRef.current;
    const line =
      current.mode === "code"
        ? codeCursorLine.current
        : editor && compiled.blockLines
          ? lineForBlock(compiled.blockLines, editor.state.selection.$from.index(0))
          : null;
    const point = line === null ? null : await api.synctexToPdf(compiled.pdfId, line).catch(() => null);
    if (!point) {
      notify(t("Für diese Stelle gibt es keine Zuordnung – bitte neu kompilieren."));
      return;
    }
    setView((value) => ({ ...value, showPdf: true }));
    setPdfReveal({ ...point, token: Date.now() });
  }, [editor, notify, t]);

  const exportPdf = useCallback(async () => {
    const pdfId = await compile();
    if (pdfId === null) {
      notify(t("Das PDF konnte nicht erzeugt werden – siehe Meldungen in der PDF-Vorschau."), "error");
      return;
    }
    const name = (stateRef.current.docState?.name || "dokument").replace(/\.[^.]+$/, "");
    const path = await save({ title: t("PDF speichern"), defaultPath: `${name}.pdf`, filters: [{ name: "PDF", extensions: ["pdf"] }] });
    if (!path) return;
    try {
      await api.savePdf(pdfId, path);
      notify(`${t("PDF gespeichert:")} ${fileName(path)}`);
      setBackstage(null);
    } catch (error) {
      await dialogs.alert(t("PDF speichern"), errorText(error));
    }
  }, [compile, dialogs, notify, t]);

  const savePdf = useCallback(async () => {
    const pdfId = lastCompiled.current?.pdfId;
    if (!pdfId) return exportPdf();
    const name = (stateRef.current.docState?.name || "dokument").replace(/\.[^.]+$/, "");
    const path = await save({ title: t("PDF speichern"), defaultPath: `${name}.pdf`, filters: [{ name: "PDF", extensions: ["pdf"] }] });
    if (!path) return;
    try {
      await api.savePdf(pdfId, path);
      notify(`${t("PDF gespeichert:")} ${fileName(path)}`);
    } catch (error) {
      await dialogs.alert(t("PDF speichern"), errorText(error));
    }
  }, [dialogs, exportPdf, notify, t]);

  // Live-PDF (optional, bei geöffneter Vorschau): 600 ms nach der letzten Änderung (R3-7)
  useEffect(() => {
    if (!prefs.autoCompile || !view.showPdf || !editor) return;
    let timer: number | undefined;
    const schedule = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => void autoCompileRef.current(), LIVE_DEBOUNCE_MS);
    };
    editor.on("update", schedule);
    return () => {
      window.clearTimeout(timer);
      editor.off("update", schedule);
    };
  }, [editor, prefs.autoCompile, view.showPdf]);
  useEffect(() => {
    if (!prefs.autoCompile || !view.showPdf || mode !== "code") return;
    const timer = window.setTimeout(() => void autoCompileRef.current(), LIVE_DEBOUNCE_MS);
    return () => window.clearTimeout(timer);
  }, [code, mode, prefs.autoCompile, view.showPdf]);

  return { lastMessages, compileBusy, compiledPdf, review, setReview, pdfReveal, offerPackageDownload, compile, compileRef, revealBlock, jumpFromPdf, jumpToMessage, runReview, showInPdf, exportPdf, savePdf };
}
