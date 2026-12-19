// LaTeX-Spiegel (F41-6): Seitenleiste rechts zeigt PDF oder nur lesbaren LaTeX-Code, der der Schreibmarke folgt (K2).
// Aus App.tsx ausgelagert (zusammenhängender Block, gleiche Effekt-Reihenfolge).
import { useCallback, useEffect, useState } from "react";
import type { Editor } from "@tiptap/core";
import type { Transaction } from "@tiptap/pm/state";
import { api } from "../api";
import { hintAt } from "../editor/cursorSync";
import type { DocumentSettings } from "../latex/settings";
import { documentJson } from "./documentState";
import { isPartialDocument, wrapPartial } from "./partialFile";
import type { StateSnapshot } from "./documentState";

export type LatexMirrorContext = {
  editor: Editor | null;
  showPdf: boolean;
  mode: "visual" | "code";
  settings: DocumentSettings;
  customPreamble: string | null;
  contentVersion: number;
  stateRef: { current: StateSnapshot };
  docCode: { current: string | null };
};

export function useLatexMirror({ editor, showPdf, mode, settings, customPreamble, contentVersion, stateRef, docCode }: LatexMirrorContext) {
  // Seitenleiste rechts: PDF oder nur lesbarer LaTeX-Code (folgt der Schreibmarke, K2)
  const [sidePane, setSidePane] = useState<"pdf" | "code">(() => {
    try {
      return localStorage.getItem("visutex-side-pane") === "code" ? "code" : "pdf";
    } catch {
      return "pdf";
    }
  });
  const chooseSidePane = useCallback((pane: "pdf" | "code") => {
    setSidePane(pane);
    try {
      localStorage.setItem("visutex-side-pane", pane);
    } catch {
      // nur Komfort
    }
  }, []);
  const showMirror = showPdf && sidePane === "code" && mode === "visual";
  const [mirror, setMirror] = useState<{ text: string; cursor: { line: number; column: number } | null } | null>(null);
  const [mirrorBusy, setMirrorBusy] = useState(false);
  useEffect(() => {
    if (!showMirror || !editor) return;
    let cancelled = false;
    // letzter Export (bei reiner Bewegung der Schreibmarke nicht neu exportieren)
    let exported: { text: string; blockLines: Array<[number, number]> } | null = null;
    let exportTimer: number | undefined;
    let cursorTimer: number | undefined;
    let running = false;
    let again = false;
    const locate = async () => {
      if (!exported || cancelled) return;
      const base = exported;
      try {
        const anchor = hintAt(editor.state.doc, editor.state.selection.from);
        const cursor = await api.cursorToCode(base.text, base.blockLines, anchor.block, anchor.hint);
        if (!cancelled && exported === base) setMirror({ text: base.text, cursor: { line: cursor.line, column: cursor.column } });
      } catch {
        if (!cancelled && exported === base) setMirror({ text: base.text, cursor: null });
      }
    };
    const refresh = async () => {
      if (running) {
        again = true;
        return;
      }
      running = true;
      setMirrorBusy(true);
      try {
        const current = stateRef.current;
        // Teildatei ohne Präambel: vollständiges Dokument wie in Vorschau und Code-Ansicht
        const exact = isPartialDocument(current) ? null : docCode.current;
        const result = await api.exportDocument(documentJson(editor), current.settings, current.customPreamble, exact, isPartialDocument(current));
        if (cancelled) return;
        const original =
          exact ?? (isPartialDocument(current) && docCode.current !== null ? wrapPartial(docCode.current, result.generatedPreamble) : null);
        exported = { text: original ?? result.latex, blockLines: result.blockLines };
        await locate();
      } catch {
        // Export nicht möglich (z. B. während des Ladens) – beim nächsten Mal
      } finally {
        running = false;
        if (!cancelled) setMirrorBusy(false);
        if (again && !cancelled) {
          again = false;
          void refresh();
        }
      }
    };
    // nur bei Pausen exportieren (Tippen bleibt flüssig); Schreibmarke schneller nachführen
    const onUpdate = () => {
      window.clearTimeout(exportTimer);
      exportTimer = window.setTimeout(() => void refresh(), 500);
    };
    const onSelection = ({ transaction }: { transaction: Transaction }) => {
      if (transaction.docChanged) return;
      window.clearTimeout(cursorTimer);
      cursorTimer = window.setTimeout(() => void locate(), 150);
    };
    void refresh();
    editor.on("update", onUpdate);
    editor.on("selectionUpdate", onSelection);
    return () => {
      cancelled = true;
      window.clearTimeout(exportTimer);
      window.clearTimeout(cursorTimer);
      editor.off("update", onUpdate);
      editor.off("selectionUpdate", onSelection);
    };
  }, [showMirror, editor, settings, customPreamble, contentVersion]);

  return { showMirror, chooseSidePane, mirror, mirrorBusy };
}
